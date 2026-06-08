#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct JolPreferences {

    pub(crate) allow_page: i32,

    pub(crate) allow_find: i32,

    pub(crate) lang_filter: i32,

    pub(crate) lobby_music: i32,

    pub(crate) show_all: i32,

    pub(crate) display_asian: i32,

    pub(crate) display_latin: i32,

    pub(crate) display_buddies: bool,

    pub(crate) display_clan: bool,
}

impl Default for JolPreferences {
    fn default() -> Self {
        Self {
            allow_page: 1,
            allow_find: 1,
            lang_filter: 1,
            lobby_music: 1,
            show_all: 1,
            display_asian: 1,
            display_latin: 1,
            display_buddies: false,
            display_clan: false,
        }
    }
}
