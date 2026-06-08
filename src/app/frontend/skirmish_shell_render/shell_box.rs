use crate::app::process_assets::ProcessAssets;
use crate::ui::shell::modal::{BoxParts, ShellBox};

pub(crate) fn skirmish_parts(shell_box: &ShellBox, (w, h): (i32, i32)) -> BoxParts {
    shell_box.parts(w, h, crate::ui::shell::geom::RETAIL_SCALE)
}

pub(crate) fn choose_map_prompt_shell_box(
    process_assets: &ProcessAssets,
    prompt: &crate::ui::skirmish_shell::ChooseMapPrompt,
) -> ShellBox {
    let (body, ok) = super::text::choose_map_prompt_labels(process_assets, prompt);
    let cancel = process_assets.csf_label("GUI:Cancel", "Cancel");
    prompt.shell_box(body, ok, cancel)
}
