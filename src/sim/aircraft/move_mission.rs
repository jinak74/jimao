pub(crate) trait MoveHost {

    fn nav_com(&self) -> bool;

    fn enter_idle_mode(&mut self);

    fn assign_attack_cell(&mut self);

    fn move_to_nav_com(&mut self);

    fn is_moving(&mut self) -> bool;

    fn nav_cell_is_own(&mut self) -> bool;

    fn nav_cell_free(&mut self) -> bool;

    fn epilogue(&mut self) -> i32;
}

pub(crate) fn move_visit(state: u8, host: &mut impl MoveHost) -> (u8, i32) {
    let state = match state {
        0 => {
            if host.nav_com() {
                host.assign_attack_cell();
                1
            } else {
                host.enter_idle_mode();
                0
            }
        }
        1 => {
            if !host.nav_com() {
                host.enter_idle_mode();
                return (state, 1);
            }
            host.move_to_nav_com();
            return (2, 1);
        }
        2 | 4 => {
            let state = if !host.is_moving() || host.nav_com() && host.nav_cell_is_own() {
                3
            } else if host.nav_com() && !host.nav_cell_free() {
                0
            } else {
                4
            };
            return (state, 1);
        }
        3 => {
            if !host.is_moving() {
                host.enter_idle_mode();
            }
            return (state, 1);
        }
        state => state,
    };
    (state, host.epilogue())
}
