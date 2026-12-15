use iced::Theme;

pub fn theme_from_str(value: &str) -> Theme {
    match value.to_ascii_lowercase().as_str() {
        "light" => Theme::Light,
        "dark" => Theme::Dark,
        "dracula" => Theme::Dracula,
        "nord" => Theme::Nord,
        "solarized_light" | "solarized-light" | "solarizedlight" => Theme::SolarizedLight,
        "solarized_dark" | "solarized-dark" | "solarizeddark" => Theme::SolarizedDark,
        "gruvbox_light" | "gruvbox-light" | "gruvboxlight" => Theme::GruvboxLight,
        "gruvbox_dark" | "gruvbox-dark" | "gruvboxdark" => Theme::GruvboxDark,
        "catppuccin_latte" | "catppuccin-latte" | "catppuccinlatte" => Theme::CatppuccinLatte,
        "catppuccin_macchiato" | "catppuccin-macchiato" | "catppuccinmacchiato" => {
            Theme::CatppuccinMacchiato
        }
        "catppuccin_mocha" | "catppuccin-mocha" | "catppuccinmocha" => Theme::CatppuccinMocha,
        "tokyo_night" | "tokyo-night" | "tokyonight" => Theme::TokyoNight,
        "tokyo_night_storm" | "tokyo-night-storm" | "tokyonightstorm" => Theme::TokyoNightStorm,
        "tokyo_night_light" | "tokyo-night-light" | "tokyonightlight" => Theme::TokyoNightLight,
        "kanagawa_wave" | "kanagawa-wave" | "kanagawawave" => Theme::KanagawaWave,
        "kanagawa_dragon" | "kanagawa-dragon" | "kanagawadragon" => Theme::KanagawaDragon,
        "kanagawa_lotus" | "kanagawa-lotus" | "kanagawalotus" => Theme::KanagawaLotus,
        "moonfly" => Theme::Moonfly,
        "nightfly" => Theme::Nightfly,
        "oxocarbon" => Theme::Oxocarbon,
        "ferra" => Theme::Ferra,
        _ => Theme::CatppuccinFrappe,
    }
}
