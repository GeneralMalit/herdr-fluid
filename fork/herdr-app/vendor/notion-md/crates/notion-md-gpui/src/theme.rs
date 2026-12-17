//! Theme tokens mirrored from `src/notion-md.css`.

use gpui::{rgb, Hsla, WindowAppearance};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
    Auto,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub bg: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub border: Hsla,
    pub code: Hsla,
    pub link: Hsla,
    pub added: Hsla,
    pub removed: Hsla,
    pub selection: Hsla,
    pub comment: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub ui_bg: Hsla,
    pub ui_field: Hsla,
    pub ui_fg: Hsla,
    pub ui_muted: Hsla,
    pub ui_border: Hsla,
    pub ui_hover: Hsla,
    pub ui_active: Hsla,
    pub ui_active_fg: Hsla,
    pub ui_red: Hsla,
    pub ui_green: Hsla,
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn alpha(hex: u32, a: f32) -> Hsla {
    let mut color: Hsla = rgb(hex).into();
    color.a = a;
    color
}

impl Theme {
    pub fn light() -> Theme {
        Theme {
            dark: false,
            bg: c(0xffffff),
            text: c(0x192338),
            muted: c(0x506078),
            border: c(0xd8dee9),
            code: c(0xf3f5fa),
            link: c(0x4945c6),
            added: c(0x167044),
            removed: c(0xad3835),
            selection: c(0xe1e0ff),
            comment: c(0xf3e6b0),
            accent: c(0x0d6e64),
            on_accent: c(0xffffff),
            ui_bg: c(0xffffff),
            ui_field: c(0xffffff),
            ui_fg: c(0x1f1e1b),
            ui_muted: c(0x6b6963),
            ui_border: c(0xdedbd3),
            ui_hover: c(0xf2f1ed),
            ui_active: c(0xdff2ee),
            ui_active_fg: c(0x0b5e56),
            ui_red: c(0xb42318),
            ui_green: c(0x16794c),
        }
    }

    pub fn dark() -> Theme {
        Theme {
            dark: true,
            bg: c(0x191e2b),
            text: c(0xedf1fa),
            muted: c(0xb3bdd1),
            border: c(0x414b60),
            code: c(0x242b3b),
            link: c(0xb2aeff),
            added: c(0x86dba8),
            removed: c(0xff9b93),
            selection: c(0x403d72),
            comment: c(0x534624),
            accent: c(0x7c3aed),
            on_accent: c(0xffffff),
            ui_bg: c(0x24221f),
            ui_field: c(0x1b1a17),
            ui_fg: c(0xf2efe8),
            ui_muted: c(0xaaa59b),
            ui_border: c(0x403c36),
            ui_hover: c(0x302d28),
            ui_active: c(0x1f3b37),
            ui_active_fg: c(0x7dd3c7),
            ui_red: c(0xf0736a),
            ui_green: c(0x5fc98e),
        }
    }

    pub fn from_mode(mode: ThemeMode, appearance: WindowAppearance) -> Theme {
        let dark = match mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::Auto => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        if dark {
            Theme::dark()
        } else {
            Theme::light()
        }
    }

    pub fn selection_fill(&self) -> Hsla {
        alpha(if self.dark { 0x7c78c8 } else { 0xc7c5ff }, 0.55)
    }

    pub fn comment_bg(&self) -> Hsla {
        self.comment
    }

    pub fn removed_tint(&self) -> Hsla {
        alpha(if self.dark { 0x5a2a28 } else { 0xfbe9e7 }, 0.55)
    }

    pub fn added_tint(&self) -> Hsla {
        alpha(if self.dark { 0x1f3d2d } else { 0xe8f6ee }, 0.55)
    }

    pub fn shadow(&self) -> Hsla {
        alpha(0x1f1e1b, 0.18)
    }
}
