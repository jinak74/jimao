#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum GameScreen {

    #[default]
    MainMenu,

    Loading,

    InGame,

    MissionResult { title: String, detail: String },
}
