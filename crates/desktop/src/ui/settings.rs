use super::*;
use quxia_core::ColorScheme;

impl PlayerApp {
    pub(super) fn settings_button(&mut self, ui: &mut Ui, at: Pos2) {
        if icon(ui, at, ph::GEAR, "设置", self.settings_open) {
            self.settings_open = !self.settings_open;
        }
    }

    pub(crate) fn settings_panel(&mut self, ctx: &Context) {
        if !self.settings_open {
            return;
        }
        let mut scheme = self.settings.scheme;
        let mut export = false;
        let mut import = false;
        Window::new("设置")
            .open(&mut self.settings_open)
            .collapsible(false)
            .resizable(false)
            .default_width(420.)
            .default_pos(ctx.content_rect().center() - vec2(210., 170.))
            .show(ctx, |ui| {
                ui.set_width(420.);
                ui.label("外观");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut scheme, ColorScheme::Dark, "深色");
                    ui.radio_value(&mut scheme, ColorScheme::Light, "浅色");
                });
                ui.separator();
                ui.label("歌词、封面和标签");
                ui.horizontal(|ui| {
                    export = ui.button("导出…").clicked();
                    import = ui
                        .add_enabled(!self.readonly, Button::new("导入…"))
                        .on_disabled_hover_text("只读模式不能写回文件")
                        .on_hover_text("按艺人、标题和时长对上曲目，只补空缺")
                        .clicked();
                });
                ui.colored_label(
                    muted(),
                    "导出当前曲库里的歌词、封面和标签。导入时时长相差 3 秒以内算同一首，已有内容保持不变。",
                );
                if let Some(note) = &self.metadata_note {
                    ui.label(note);
                }
            });
        if scheme != self.settings.scheme {
            self.settings.scheme = scheme;
            crate::theme::apply(ctx, scheme);
            self.send(Cmd::Settings(self.settings.clone()));
        }
        if export {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("导出歌词、封面和标签")
                .set_file_name("曲匣元数据.zip")
                .add_filter("Zip", &["zip"])
                .save_file()
            {
                self.send(Cmd::Export(path));
            }
        }
        if import {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("导入歌词、封面和标签")
                .add_filter("Zip", &["zip"])
                .pick_file()
            {
                self.send(Cmd::Import(path));
            }
        }
    }
}
