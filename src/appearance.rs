use eframe::egui::{
    Color32, Context, FontId, Stroke, SystemTheme, TextStyle, Theme, ThemePreference,
    ViewportCommand, vec2,
};

pub const STORAGE_KEY: &str = "rdf.appearance";

pub fn parse(value: &str) -> Option<ThemePreference> {
    match value {
        "system" => Some(ThemePreference::System),
        "light" => Some(ThemePreference::Light),
        "dark" => Some(ThemePreference::Dark),
        _ => None,
    }
}

pub fn stored_value(preference: ThemePreference) -> &'static str {
    match preference {
        ThemePreference::System => "system",
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
    }
}

pub fn apply(ctx: &Context, preference: ThemePreference) {
    ctx.set_theme(preference);
    let chrome = match preference {
        ThemePreference::System => SystemTheme::SystemDefault,
        ThemePreference::Light => SystemTheme::Light,
        ThemePreference::Dark => SystemTheme::Dark,
    };
    ctx.send_viewport_cmd(ViewportCommand::SetTheme(chrome));
}

pub const CHOICES: [(ThemePreference, &str); 3] = [
    (ThemePreference::System, "跟隨系統"),
    (ThemePreference::Light, "淺色"),
    (ThemePreference::Dark, "深色"),
];

#[derive(Clone, Copy)]
pub struct Palette {
    pub surface: Color32,
    pub sidebar: Color32,
    pub workspace: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub action: Color32,
    pub selection: Color32,
    pub error: Color32,
}

impl Palette {
    pub fn for_theme(theme: Theme) -> Self {
        match theme {
            Theme::Light => Self {
                surface: Color32::WHITE,
                sidebar: Color32::from_rgb(247, 247, 248),
                workspace: Color32::from_rgb(238, 240, 245),
                border: Color32::from_rgb(220, 225, 233),
                text: Color32::from_rgb(25, 32, 48),
                muted: Color32::from_rgb(84, 94, 112),
                accent: Color32::from_rgb(0, 47, 167),
                action: Color32::from_rgb(0, 47, 167),
                selection: Color32::from_rgb(232, 239, 255),
                error: Color32::from_rgb(162, 33, 55),
            },
            Theme::Dark => Self {
                surface: Color32::from_rgb(29, 33, 41),
                sidebar: Color32::from_rgb(36, 41, 51),
                workspace: Color32::from_rgb(19, 22, 28),
                border: Color32::from_rgb(58, 66, 82),
                text: Color32::from_rgb(237, 241, 248),
                muted: Color32::from_rgb(170, 182, 201),
                accent: Color32::from_rgb(151, 181, 255),
                action: Color32::from_rgb(43, 84, 181),
                selection: Color32::from_rgb(41, 58, 91),
                error: Color32::from_rgb(255, 150, 158),
            },
        }
    }

    pub fn current(ctx: &Context) -> Self {
        Self::for_theme(ctx.theme())
    }
}

pub fn configure(ctx: &Context) {
    for theme in [Theme::Light, Theme::Dark] {
        let colors = Palette::for_theme(theme);
        let mut style = (*ctx.style_of(theme)).clone();
        let visuals = &mut style.visuals;
        visuals.override_text_color = Some(colors.text);
        visuals.weak_text_color = Some(colors.muted);
        visuals.hyperlink_color = colors.accent;
        visuals.error_fg_color = colors.error;
        visuals.panel_fill = colors.surface;
        visuals.window_fill = colors.surface;
        visuals.window_stroke = Stroke::new(1.0_f32, colors.border);
        visuals.extreme_bg_color = colors.workspace;
        visuals.widgets.inactive.bg_fill = colors.sidebar;
        visuals.widgets.inactive.weak_bg_fill = colors.sidebar;
        visuals.widgets.hovered.weak_bg_fill = colors.selection;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, colors.accent);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors.border);
        visuals.selection.bg_fill = colors.selection;
        visuals.selection.stroke = Stroke::new(1.0_f32, colors.accent);
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.interact_size.y = 29.0;
        style.spacing.button_padding = vec2(10.0, 5.0);
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(14.0));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(14.0));
        style
            .text_styles
            .insert(TextStyle::Heading, FontId::proportional(21.0));
        ctx.set_style_of(theme, style);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::RawInput;

    #[test]
    fn system_tracks_theme_changes_and_dark_can_be_forced() {
        let ctx = Context::default();
        configure(&ctx);
        ctx.set_theme(ThemePreference::System);
        for theme in [Theme::Light, Theme::Dark] {
            let _ = ctx.run(
                RawInput {
                    system_theme: Some(theme),
                    ..Default::default()
                },
                |ctx| {
                    assert_eq!(ctx.theme(), theme);
                    assert_eq!(
                        ctx.style().visuals.window_fill,
                        Palette::for_theme(theme).surface
                    );
                },
            );
        }
        ctx.set_theme(ThemePreference::Dark);
        let _ = ctx.run(
            RawInput {
                system_theme: Some(Theme::Light),
                ..Default::default()
            },
            |ctx| {
                assert_eq!(ctx.theme(), Theme::Dark);
            },
        );
    }

    #[test]
    fn theme_options_round_trip_through_storage_values() {
        for (preference, _) in CHOICES {
            assert_eq!(parse(stored_value(preference)), Some(preference));
        }
        assert_eq!(parse("invalid"), None);
    }
}
