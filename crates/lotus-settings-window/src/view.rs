use iced::widget::container;
use iced::{Element, Fill, Right};
use lotus_framework_ui::controls::{ActionHeight, ActionWidth, Button};
use lotus_framework_ui::status::{self, Kind};
use lotus_framework_ui::{desktop, layout, settings};

use super::{
    ACTIVE_SETTINGS_PAGE, Edit, Message, Page, Pending, Settings, general, shell_settings,
    support,
};

impl Settings {
    fn preferences(&self) -> Element<'_, Message> {
        let Some(session) = &self.session else {
            let (kind, text) = self
                .notice
                .map_or((Kind::Waiting, "Connecting to Lotus…"), |notice| {
                    (Kind::Attention, notice)
                });
            return settings::titled_page(
                self.page.title(),
                status::Notice::new(kind, text).view(),
            );
        };
        let body = match session.pending {
            Some(Pending::Save) => {
                status::Notice::new(Kind::Waiting, "Saving settings…").view()
            }
            Some(Pending::PickMascot) => {
                status::Notice::new(Kind::Waiting, "Choosing dock image…").view()
            }
            Some(Pending::Update(_)) => {
                status::Notice::new(Kind::Waiting, "Lotus is working on an update.").view()
            }
            Some(Pending::Apps) if self.page == Page::Apps => {
                session.apps.view(true).map(Message::Apps)
            }
            Some(Pending::Apps) => {
                status::Notice::new(Kind::Waiting, "Loading app icons…").view()
            }
            Some(Pending::Support(_) | Pending::Setup) => {
                status::Notice::new(Kind::Waiting, "Lotus is working…").view()
            }
            None => match self.page {
                Page::General => {
                    general::view(session.general, session.mascot, self.desktop_mode)
                        .map(Message::General)
                }
                Page::Appearance => session.draft.view(self.backdrop).map(Message::Edit),
                Page::Taskbar => {
                    shell_settings::taskbar(session.taskbar, self.desktop_mode)
                        .map(Message::Taskbar)
                }
                Page::Status => shell_settings::status(session.status).map(Message::Status),
                Page::Search => shell_settings::search(session.search, self.desktop_mode)
                    .map(Message::Search),
                Page::Apps => session.apps.view(false).map(Message::Apps),
                Page::About | Page::Support => {
                    unreachable!("This page has no settings draft")
                }
            },
        };
        let feedback = self
            .notice
            .map(|notice| status::Notice::new(Kind::Attention, notice).view());
        let (label, width) = if session.requires_restart() {
            ("Apply and restart", ActionWidth::Dialog)
        } else {
            ("Apply", ActionWidth::Footer)
        };
        let actions = [
            Button::new("Revert", session.can_revert().then_some(Message::Revert))
                .width(ActionWidth::Footer)
                .height(ActionHeight::Large)
                .view(),
            Button::new(label, session.can_apply().then_some(Message::Apply))
                .primary()
                .width(width)
                .height(ActionHeight::Large)
                .view(),
        ];
        let actions = layout::actions(actions.map(super::workspace::footer_action));
        let footer = container(actions).width(Fill).align_x(Right);
        let body = if self.page == Page::Appearance && session.pending.is_none() {
            body
        } else {
            layout::scroll(container(body).padding([0, 16]).width(Fill), None)
        };
        let footer =
            iced::widget::column([Element::from(footer)].into_iter().chain(feedback))
                .spacing(8);
        iced::widget::column![body, footer].spacing(8).into()
    }

    pub(super) fn view(&self) -> Element<'_, Message> {
        if let Some(setup) = &self.setup {
            let pending = self
                .session
                .as_ref()
                .is_some_and(|session| session.pending.is_some());
            return desktop::Window::standalone().view(
                iced::widget::column![
                    iced::widget::mouse_area(
                        iced::widget::Space::new().width(Fill).height(24)
                    )
                    .on_press(Message::Drag),
                    setup.view(pending).map(Message::Setup),
                    iced::widget::Space::new().height(24)
                ]
                .into(),
                None,
                |_| Message::Sent,
            );
        }
        let body = match (self.page, &self.session) {
            (Page::About, Some(session)) => super::workspace::identity(
                &self.version,
                session.saved.general.update_channel.label(),
                match session.pending {
                    Some(
                        Pending::Save
                        | Pending::PickMascot
                        | Pending::Apps
                        | Pending::Support(_)
                        | Pending::Setup,
                    ) => None,
                    Some(Pending::Update(_)) | None => self
                        .updates
                        .as_ref()
                        .map(|updates| updates.view(session.has_changes())),
                },
            ),
            (Page::Support, Some(session)) => {
                let pending = match session.pending {
                    Some(Pending::Support(action)) => Some(action),
                    _ => None,
                };
                let tools = self
                    .support
                    .view(pending, session.pending.is_none())
                    .map(Message::Support);
                if self.support.restart_required() {
                    tools
                } else {
                    let back = Button::new("About", Message::Page(Page::About))
                        .icon(lotus_framework_ui::icons::Icon::Return)
                        .view();
                    iced::widget::column![container(back).padding([0, 8]), tools]
                        .spacing(12)
                        .into()
                }
            }
            _ => self.preferences(),
        };
        let panel = if self.confirm_close.is_some() {
            Some(settings::discard_changes(
                ACTIVE_SETTINGS_PAGE,
                Message::CancelClose,
                Message::DiscardAndClose,
            ))
        } else if self.support.confirming() {
            self.support.panel(Message::Support)
        } else {
            self.session
                .as_ref()
                .and_then(|session| session.draft.panel(Message::Edit))
        };
        super::workspace::sidebar(self).view(super::workspace::page(body), panel, |_| {
            if self.confirm_close.is_some() {
                Message::CancelClose
            } else if self.support.confirming() {
                Message::Support(support::Event::Cancel)
            } else {
                Message::Edit(Edit::CloseEditor)
            }
        })
    }
}
