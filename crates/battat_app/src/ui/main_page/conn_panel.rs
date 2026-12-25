use std::time::{SystemTime, UNIX_EPOCH};

use crate::ui::{
    app::ButtonStyle,
    message::BattatMessage,
    state::{BattatState, XrayStatus},
};

#[cfg(feature = "proxy_mode")]
use crate::storage::settings::ProxyMode;

use iced::{
    Alignment, Element, Font, Length,
    font::Weight,
    widget::{button, column, container, progress_bar, row, space, text},
};

#[cfg(feature = "proxy_mode")]
pub fn mode_switcher(state: &BattatState) -> Element<'_, BattatMessage> {
    let enabled = state.xray_ready();

    let (none_style, sysproxy_style, tun_style): (ButtonStyle, ButtonStyle, ButtonStyle) =
        match state.proxy_mode {
            ProxyMode::None => (button::secondary, button::subtle, button::subtle),
            ProxyMode::SysProxy => (button::subtle, button::secondary, button::subtle),
            ProxyMode::Tun => (button::subtle, button::subtle, button::secondary),
        };

    let none_button = button(text("None").align_x(Alignment::Center))
        .style(none_style)
        .width(Length::Fixed(85.0));
    let none_button = if enabled {
        none_button.on_press(BattatMessage::SetProxyMode(ProxyMode::None))
    } else {
        none_button
    };

    let sysproxy_button = button(text("SysProxy").align_x(Alignment::Center))
        .style(sysproxy_style)
        .width(Length::Fixed(85.0));
    let sysproxy_button = if enabled {
        sysproxy_button.on_press(BattatMessage::SetProxyMode(ProxyMode::SysProxy))
    } else {
        sysproxy_button
    };

    let tun_button = button(text("TUN").align_x(Alignment::Center))
        .style(tun_style)
        .width(Length::Fixed(85.0));
    let tun_button = if enabled {
        tun_button.on_press(BattatMessage::SetProxyMode(ProxyMode::Tun))
    } else {
        tun_button
    };

    container(row![none_button, sysproxy_button, tun_button].spacing(4)).into()
}

fn format_duration(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let seconds = seconds % 60;

    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "progress is clamped to 0..=1, so the percentage is always a small positive integer"
)]
fn xray_status(state: &BattatState) -> Option<Element<'_, BattatMessage>> {
    match &state.xray_status {
        XrayStatus::Checking => Some(text("Checking Xray...").size(13).into()),
        XrayStatus::Downloading { progress } => {
            let percent = (progress * 100.0).round() as u32;

            Some(
                column![
                    text(format!("Downloading Xray... {percent}%")).size(13),
                    progress_bar(0.0..=1.0, *progress).girth(Length::Fixed(6.0)),
                ]
                .spacing(6)
                .into(),
            )
        }
        XrayStatus::Installing => Some(text("Installing Xray...").size(13).into()),
        XrayStatus::Ready => None,
        XrayStatus::Failed(err) => Some(
            column![
                text("Xray download failed").size(13),
                text(err).size(11).width(Length::Fill),
                button(text("Retry").align_x(Alignment::Center))
                    .width(Length::Fill)
                    .on_press(BattatMessage::RetryXrayDownload),
            ]
            .spacing(6)
            .into(),
        ),
    }
}

pub fn connection_panel(state: &BattatState) -> Element<'_, BattatMessage> {
    let (duration_string, connected_string, connect_btn_style): (String, String, ButtonStyle) =
        match state.connected_at {
            Some(connected_at) => (
                format_duration(
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .expect("time should go forward")
                        .as_secs()
                        .saturating_sub(connected_at),
                ),
                "CONNECTED".to_string(),
                button::primary,
            ),
            None => (
                "00:00:00".to_string(),
                "DISCONNECTED".to_string(),
                button::secondary,
            ),
        };

    let mut power_button = button(
        row![
            column![
                text(connected_string)
                    .font(Font {
                        weight: Weight::Bold,
                        ..Default::default()
                    })
                    .size(17)
                    .align_x(Alignment::End),
                text(duration_string)
                    .font(Font {
                        weight: Weight::Bold,
                        ..Default::default()
                    })
                    .size(20)
                    .align_x(Alignment::End),
            ]
            .align_x(Alignment::Center)
            .width(Length::Fill)
        ]
        .spacing(5)
        .padding(14)
        .height(Length::Fill)
        .width(Length::Fill),
    )
    .style(connect_btn_style)
    .width(255)
    .height(80);

    if state.is_synced && state.xray_ready() && state.selected_server.is_some() {
        power_button = power_button.on_press(BattatMessage::ToggleConnection);
    }

    let mut delete_button = button(text("Delete server").align_x(Alignment::Center))
        .style(button::danger)
        .width(Length::Fixed(255.0))
        .height(Length::Fixed(40.0));

    if state.selected_server.is_some() && state.is_synced {
        delete_button = delete_button.on_press(BattatMessage::DeleteSelectedServer);
    }

    let mut import_button = button(text("Import from clipboard").align_x(Alignment::Center))
        .style(button::secondary)
        .width(Length::Fixed(255.0))
        .height(Length::Fixed(40.0));

    if state.is_synced {
        import_button = import_button.on_press(BattatMessage::ImportClipboard);
    }

    let mut layout = column![power_button].spacing(20);

    #[cfg(feature = "proxy_mode")]
    {
        layout = layout.push(mode_switcher(state));
    }

    if let Some(status) = xray_status(state) {
        layout = layout.push(status);
    }

    if let Some(error) = &state.last_error {
        layout = layout.push(text(error).size(11).width(Length::Fill));
    }

    if !state.is_synced && state.last_error.is_some() {
        layout = layout.push(
            button(text("Retry daemon sync").align_x(Alignment::Center))
                .style(button::secondary)
                .width(Length::Fixed(255.0))
                .height(Length::Fixed(40.0))
                .on_press(BattatMessage::ReconcileDaemon),
        );
    }

    layout = layout
        .push(space::vertical())
        .push(delete_button)
        .push(import_button);

    container(layout)
        .height(Length::Fill)
        .width(Length::Shrink)
        .into()
}
