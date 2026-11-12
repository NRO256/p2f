#![cfg_attr(not(test), windows_subsystem = "windows")]

mod config;
mod fs;
mod ui;

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("予期しないエラーが発生しました:\n{info}");
        let _ = std::fs::write("p2f_error.log", &msg);
        ui::helpers::show_error_dialog("P2F 異常終了", &msg);
    }));

    if let Err(err) = ui::run_app() {
        let _ = std::fs::write("p2f_error.log", format!("起動エラー: {err}\n"));
        ui::helpers::show_error_dialog("P2F 起動エラー", &err);
        std::process::exit(1);
    }
}
