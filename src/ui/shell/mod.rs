pub mod abort;
pub mod checkbox;
pub mod connection;
pub mod controller;
pub mod descriptor;
pub mod diplomacy;
pub mod game_speed;
pub mod geom;
pub mod in_game_options_state;
pub mod in_game_shell;
pub mod layout;
pub mod layout_data;
pub mod menu_page;
pub mod modal;
pub mod page;
pub mod paging;
pub mod pause_menu;
pub mod restate;
pub mod saved_file_input;
pub mod saved_games;
pub mod slide;
pub mod sound;
pub mod static_reveal;
pub mod warning_monitor;
pub mod keyboard;

#[cfg(all(test, tests_ui))]
mod ftol_tests {
    #[test]
    fn list_ftol_matches_the_x87_model() {
        for v in [0.0, -0.0, 0.99, -0.99, 13.999999, 2147483647.9, 2147483648.0, -2147483649.5,
            9.3e18, -9.3e18, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300]
        {
            assert_eq!(
                jimao_gui::shell::list::ftol_f64(v),
                crate::util::native_x87::X87Chop53::ftol_f64_low_masked(v),
                "{v}"
            );
        }
    }
}
