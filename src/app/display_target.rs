use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::monitor::MonitorHandle;
use winit::window::{Fullscreen, Window};

use crate::ui::main_menu_dialogs::options::{DisplayChoice, DisplayTarget};

pub(crate) fn attached_displays(
    monitors: impl Iterator<Item = MonitorHandle>,
) -> Vec<MonitorChoice> {
    monitors
        .filter_map(|monitor| {
            let id = monitor.name()?;
            let size = monitor.size();
            let refresh_millihertz = monitor.refresh_rate_millihertz();
            Some(MonitorChoice {
                handle: monitor,
                choice: DisplayChoice {
                    id,
                    width: size.width,
                    height: size.height,
                    refresh_millihertz,
                },
            })
        })
        .collect()
}

pub(crate) struct MonitorChoice {
    pub(crate) handle: MonitorHandle,
    pub(crate) choice: DisplayChoice,
}

impl MonitorChoice {

    pub(crate) fn choice(&self) -> &DisplayChoice {
        &self.choice
    }
}

pub(crate) fn current_displays(window: &crate::app::state::PlatformWindow) -> Vec<MonitorChoice> {
    attached_displays(window.available_monitors())
}

pub(crate) fn current_displays_for(
    event_loop: &winit::event_loop::ActiveEventLoop,
) -> Vec<MonitorChoice> {
    attached_displays(event_loop.available_monitors())
}

fn target_index<'a>(
    ids: impl IntoIterator<Item = &'a str>,
    target: &DisplayTarget,
) -> Option<usize> {
    match target {
        DisplayTarget::Auto => None,
        DisplayTarget::Fixed(wanted) => ids.into_iter().position(|id| id == wanted),
    }
}

pub(crate) fn screen_for(
    displays: &[MonitorChoice],
    target: &DisplayTarget,
) -> Option<MonitorHandle> {
    let index = target_index(
        displays.iter().map(|display| display.choice.id.as_str()),
        target,
    )?;
    Some(displays[index].handle.clone())
}

fn centered_corner(
    origin: PhysicalPosition<i32>,
    screen: PhysicalSize<u32>,
    outer: PhysicalSize<u32>,
) -> PhysicalPosition<i32> {
    PhysicalPosition::new(
        origin.x + (screen.width as i32 - outer.width as i32).max(0) / 2,
        origin.y + (screen.height as i32 - outer.height as i32).max(0) / 2,
    )
}

fn centered_outer_position(
    window: &crate::app::state::PlatformWindow,
    monitor: &MonitorHandle,
) -> PhysicalPosition<i32> {
    centered_corner(monitor.position(), monitor.size(), window.outer_size())
}

fn home_screen(
    window: &crate::app::state::PlatformWindow,
    displays: &[MonitorChoice],
    target: &DisplayTarget,
) -> Option<MonitorHandle> {
    screen_for(displays, target)
        .or_else(|| window.current_monitor())
        .or_else(|| window.primary_monitor())
}

pub(crate) fn center_at_launch(
    window: &std::sync::Arc<Window>,
    displays: &[MonitorChoice],
    target: &DisplayTarget,
) {
    let window = crate::app::state::PlatformWindow::Winit(std::sync::Arc::clone(window));
    let window = &window;
    if let Some(monitor) = home_screen(window, displays, target) {
        window.set_outer_position(centered_outer_position(window, &monitor));
    }
}

pub(crate) fn restore_launch_placement(
    window: &crate::app::state::PlatformWindow,
    displays: &[MonitorChoice],
    target: &DisplayTarget,
    size: LogicalSize<u32>,
) {
    window.set_maximized(false);
    let (inner, outer) = (window.inner_size(), window.outer_size());
    let _ = window.request_inner_size(size);
    let Some(monitor) = home_screen(window, displays, target) else {
        return;
    };
    let client: PhysicalSize<u32> = size.to_physical(monitor.scale_factor());
    let outer = PhysicalSize::new(
        client.width + outer.width.saturating_sub(inner.width),
        client.height + outer.height.saturating_sub(inner.height),
    );
    window.set_outer_position(centered_corner(monitor.position(), monitor.size(), outer));
}

pub(crate) fn center_windowed(
    window: &crate::app::state::PlatformWindow,
    displays: &[MonitorChoice],
    target: &DisplayTarget,
) {
    let Some(monitor) = screen_for(displays, target) else {
        return;
    };
    window.set_outer_position(centered_outer_position(window, &monitor));
}

pub(crate) fn window_is_on(
    window: &crate::app::state::PlatformWindow,
    displays: &[MonitorChoice],
    target: &DisplayTarget,
) -> bool {
    let Some(chosen) = screen_for(displays, target) else {
        return true;
    };
    window
        .current_monitor()
        .is_some_and(|current| current == chosen)
}

pub(crate) fn apply(
    window: &crate::app::state::PlatformWindow,
    displays: &[MonitorChoice],
    target: &DisplayTarget,
) {
    if window.fullscreen().is_none() {
        center_windowed(window, displays, target);
        return;
    }
    let Some(monitor) = screen_for(displays, target) else {
        return;
    };
    window.set_fullscreen(None);
    window.set_fullscreen(Some(Fullscreen::Borderless(Some(monitor))));
}

pub(crate) fn fullscreen_for(displays: &[MonitorChoice], target: &DisplayTarget) -> Fullscreen {
    Fullscreen::Borderless(screen_for(displays, target))
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    fn ids() -> [&'static str; 3] {
        ["\\\\.\\DISPLAY1", "\\\\.\\DISPLAY2", "\\\\.\\DISPLAY3"]
    }

    #[test]
    fn a_window_centres_on_its_screen_without_hanging_off_it() {
        let corner = |origin: (i32, i32), screen: (u32, u32), outer: (u32, u32)| {
            let corner = centered_corner(
                PhysicalPosition::new(origin.0, origin.1),
                PhysicalSize::new(screen.0, screen.1),
                PhysicalSize::new(outer.0, outer.1),
            );
            (corner.x, corner.y)
        };
        assert_eq!(corner((0, 0), (3440, 1440), (800, 632)), (1320, 404));

        assert_eq!(corner((-1280, 0), (1280, 1024), (800, 600)), (-1040, 212));

        assert_eq!(corner((0, 0), (1024, 600), (800, 632)), (112, 0));
    }

    #[test]
    fn a_named_screen_resolves_to_its_place_in_the_list() {
        assert_eq!(
            target_index(
                ids().iter().copied(),
                &DisplayTarget::Fixed("\\\\.\\DISPLAY1".to_owned())
            ),
            Some(0)
        );
        assert_eq!(
            target_index(
                ids().iter().copied(),
                &DisplayTarget::Fixed("\\\\.\\DISPLAY3".to_owned())
            ),
            Some(2)
        );
    }

    #[test]
    fn a_screen_name_that_is_gone_resolves_to_nothing() {

        assert_eq!(
            target_index(
                ids().iter().copied(),
                &DisplayTarget::Fixed("\\\\.\\DISPLAY9".to_owned())
            ),
            None
        );
    }

    #[test]
    fn matching_is_exact_rather_than_prefix_based() {

        let many = ["\\\\.\\DISPLAY10", "\\\\.\\DISPLAY1"];
        assert_eq!(
            target_index(
                many.iter().copied(),
                &DisplayTarget::Fixed("\\\\.\\DISPLAY1".to_owned())
            ),
            Some(1)
        );

        assert_eq!(
            target_index(
                many.iter().copied(),
                &DisplayTarget::Fixed("\\\\.\\display1".to_owned())
            ),
            None
        );
    }

    #[test]
    fn auto_leaves_the_window_to_the_system() {

        assert_eq!(
            target_index(ids().iter().copied(), &DisplayTarget::Auto),
            None
        );
    }

    #[test]
    fn no_attached_screens_answers_the_system_for_every_target() {

        assert_eq!(
            target_index(
                [].iter().copied(),
                &DisplayTarget::Fixed("\\\\.\\DISPLAY1".to_owned())
            ),
            None
        );
        assert_eq!(target_index([].iter().copied(), &DisplayTarget::Auto), None);
    }
}
