use iced::{
    Alignment, Element, Font, Length, Theme,
    font::Weight,
    widget::{button, column, container, row, scrollable, space, text},
};

use crate::{
    storage::model::ServerInternal,
    ui::{
        message::BattatMessage,
        state::{BattatState, ImportStatus},
    },
};

pub fn servers_panel(state: &BattatState) -> Element<'_, BattatMessage> {
    let content: Element<'_, BattatMessage> = if state.persistance.servers.is_empty() {
        empty_servers()
    } else {
        let list = scrollable(
            column(
                state
                    .persistance
                    .servers
                    .iter()
                    .enumerate()
                    .map(|(i, s)| server(i, s, state))
                    .collect::<Vec<_>>(),
            )
            .spacing(10),
        )
        .height(Length::Fill);

        list.into()
    };

    let content: Element<'_, BattatMessage> = if let Some(status) = &state.import_status {
        column![import_banner(status), content].spacing(8).into()
    } else {
        content
    };

    container(content)
        .height(Length::Fill)
        .width(Length::FillPortion(1))
        .into()
}

fn empty_servers() -> Element<'static, BattatMessage> {
    container(
        column![
            text("No servers yet")
                .font(Font {
                    weight: Weight::Semibold,
                    ..Default::default()
                })
                .size(18),
            text("Press Ctrl+V to import servers from clipboard")
                .size(13)
                .align_x(Alignment::Center),
        ]
        .spacing(10)
        .align_x(Alignment::Center),
    )
    .center(Length::Fill)
    .width(Length::Fill)
    .into()
}

fn import_banner(status: &ImportStatus) -> Element<'_, BattatMessage> {
    let (title, errors): (String, Vec<String>) = match status {
        ImportStatus::Success(message) => (message.clone(), Vec::new()),
        ImportStatus::Partial {
            imported,
            duplicates,
            errors,
        } => (
            format!("Imported {imported} server(s), skipped {duplicates} duplicate(s)"),
            errors.clone(),
        ),
        ImportStatus::Error(errors) => ("Import failed".to_string(), errors.clone()),
        ImportStatus::EmptyClipboard => (
            "Clipboard is empty".to_string(),
            vec!["Copy a share link or a JSON config and try again.".to_string()],
        ),
    };

    let mut details = column![].spacing(2);

    for error in &errors {
        details = details.push(text(error.clone()).size(11).width(Length::Fill));
    }

    let style: fn(&Theme) -> container::Style = match status {
        ImportStatus::Success(_) => container::success,
        ImportStatus::Partial { .. } => container::warning,
        ImportStatus::Error(_) | ImportStatus::EmptyClipboard => container::danger,
    };

    let dismiss = button(text("×").size(14))
        .on_press(BattatMessage::DismissImportStatus)
        .padding([0, 4])
        .style(move |theme: &Theme, button_status| {
            let palette = theme.extended_palette();
            let pair = match status {
                ImportStatus::Success(_) => palette.success.base,
                ImportStatus::Partial { .. } => palette.warning.base,
                ImportStatus::Error(_) | ImportStatus::EmptyClipboard => palette.danger.base,
            };

            let mut button_style = button::text(theme, button_status);
            button_style.text_color = pair.text;

            button_style
        });

    container(
        column![
            row![text(title).size(12).width(Length::Fill), dismiss].align_y(Alignment::Center),
            details,
        ]
        .spacing(4),
    )
    .padding(8)
    .width(Length::Fill)
    .style(style)
    .into()
}

pub fn server<'a>(
    index: usize,
    server: &'a ServerInternal,
    state: &'a BattatState,
) -> Element<'a, BattatMessage> {
    let description = if server.description.is_empty() {
        &server.protocol_stack
    } else {
        &server.description
    };

    let server_button = button(column![
        row![
            text(&server.name)
                .font(Font {
                    weight: Weight::Semibold,
                    ..Default::default()
                })
                .size(18)
                .align_x(Alignment::Start)
                .align_y(Alignment::Start),
            space::horizontal(),
            text(&server.protocol_stack)
                .size(12)
                .align_x(Alignment::End)
                .align_y(Alignment::Start)
        ],
        text(description)
            .size(12)
            .align_x(Alignment::Start)
            .align_y(Alignment::Start)
    ])
    .width(Length::Fill)
    .height(Length::Fixed(50.0))
    .style(if state.selected_server == Some(index) {
        button::primary
    } else {
        button::subtle
    });

    if state.is_synced && state.xray_ready() {
        server_button.on_press(BattatMessage::SwitchServer(index))
    } else {
        server_button
    }
    .into()
}
