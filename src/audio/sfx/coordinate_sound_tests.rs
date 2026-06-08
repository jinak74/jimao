use super::*;






pub(super) fn with_player(
    run: impl FnOnce(
        &mut SfxPlayer,
        &SoundRegistry,
        &AssetManager,
        Option<&crate::assets::audio_bag::AudioIndex>,
    ),
) {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = SfxPlayer::new() else {
        return;
    };
    player.set_volume(0.0);
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let selected_index = crate::rules::retail_ini_fixture::retail_audio_index();
    run(
        &mut player,
        definitions.sounds(),
        &assets,
        selected_index.map(|selected| &selected.index),
    );
    player.stop_all();
}
