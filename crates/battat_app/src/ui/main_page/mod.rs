use iced::{Element, Length, widget::row};

use crate::ui::{
    main_page::{conn_panel::connection_panel, servers::servers_panel},
    message::BattatMessage,
    state::BattatState,
};

mod conn_panel;
mod servers;

pub fn main_page(state: &BattatState) -> Element<'_, BattatMessage> {
    row![servers_panel(state), connection_panel(state)]
        .height(Length::Fill)
        .spacing(12)
        .padding(12)
        .into()
}
