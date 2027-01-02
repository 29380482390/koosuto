pub mod activity;
pub mod browse;
pub mod command_palette;
pub mod detail;
pub mod downloads;
pub mod extensions;
pub mod library;
pub mod onboarding;
pub mod reader;
pub mod settings;

use gpui_component::IconName;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Library,
    Browse,
    Extensions,
    Downloads,
}

impl Section {
    pub const ALL: [Self; 4] = [
        Self::Library,
        Self::Browse,
        Self::Extensions,
        Self::Downloads,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Library => "Library",
            Self::Browse => "Browse",
            Self::Extensions => "Extensions",
            Self::Downloads => "Downloads",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Library => IconName::BookOpen,
            Self::Browse => IconName::Globe,
            Self::Extensions => IconName::Network,
            Self::Downloads => IconName::HardDrive,
        }
    }
}
