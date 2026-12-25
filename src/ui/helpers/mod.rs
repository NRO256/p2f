mod clipboard;
mod shortcut;
mod sound;
mod text;
mod theme;

pub(crate) use clipboard::{
    clear_clipboard, copy_files_to_clipboard, copy_text_to_clipboard, format_paths_for_clipboard,
    has_clipboard_files, query_hdrop_paths, read_files_from_clipboard,
};
pub use shortcut::resolve_shortcut_target;
pub(crate) use sound::{play_completion_sound, stop_completion_sound};
pub use text::show_error_dialog;
pub(crate) use text::{
    ask_confirm_default_no_dialog, encode_utf16_into, focus_and_select_all, from_wide_ptr,
    get_window_dpi, get_window_text, set_window_text, show_info_dialog, to_pcwstr,
};
pub(crate) use theme::{
    PaneThemeColors, apply_control_theme, apply_window_dark_mode, current_pane_theme_colors,
    invalidate_theme_cache, is_dark_mode, is_high_contrast,
};
