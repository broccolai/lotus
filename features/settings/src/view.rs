use iced::widget::container;
use iced::{Element, Fill, Right};
use lotus_framework_ui::controls::{ActionHeight, ActionWidth, Button};
use lotus_framework_ui::status::{self, Kind};
use lotus_framework_ui::{desktop, interaction, layout, settings};

use super::{
    ACTIVE_SETTINGS_PAGE, Edit, Message, Page, Pending, Session, Settings, general,
    shell_settings, support,
};

impl Settings {
    fn preferences<'a>(&'a self, session: &'a Session) -> Element<'a, Message> {
        let body = match session.pending {
            Some(Pending::Save) => {
                status::Notice::new(Kind::Waiting, "Saving settings…").view()
            }
            Some(Pending::PickMascot) => {
                status::Notice::new(Kind::Waiting, "Choosing dock image…").view()
            }
            Some(Pending::Update) => status::Notice::new(Kind::Waiting, "Updating…").view(),
            Some(Pending::Apps { .. }) if self.page == Page::Apps => {
                session.apps.view(true).map(Message::Apps)
            }
            Some(Pending::Apps { .. }) => {
                status::Notice::new(Kind::Waiting, "Loading app icons…").view()
            }
            Some(Pending::Support(_) | Pending::Setup) => {
                status::Notice::new(Kind::Waiting, "Lotus is working…").view()
            }
            None => match self.page {
                Page::General => {
                    general::view(session.general, session.mascot).map(Message::General)
                }
                Page::Appearance => session.draft.view(self.backdrop).map(Message::Edit),
                Page::Taskbar => {
                    shell_settings::taskbar(session.taskbar).map(Message::Taskbar)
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
        let actions = [
            Button::new("Revert", session.can_revert().then_some(Message::Revert))
                .width(ActionWidth::Footer)
                .height(ActionHeight::Large)
                .view(),
            Button::new("Apply", session.can_apply().then_some(Message::Apply))
                .primary()
                .width(ActionWidth::Footer)
                .height(ActionHeight::Large)
                .view(),
        ];
        let actions = layout::actions(actions.map(super::workspace::footer_action));
        let footer = container(actions).width(Fill).align_x(Right);
        // Preference pages own their scroll viewport, including the app list while loading.
        let body = match session.pending {
            None => body,
            Some(Pending::Apps { .. }) if self.page == Page::Apps => body,
            _ => settings::preferences([body]),
        };
        let footer =
            iced::widget::column([Element::from(footer)].into_iter().chain(feedback))
                .spacing(8);
        iced::widget::column![body, super::workspace::fixed_strip(footer)]
            .spacing(12)
            .into()
    }

    pub(super) fn view(&self) -> Element<'_, Message> {
        let Some(session) = &self.session else {
            return container(super::workspace::mark(72.0)).center(Fill).into();
        };
        if let Some(setup) = &self.setup {
            let pending = session.pending.is_some();
            return desktop::Window::standalone().view(
                iced::widget::column![
                    super::install::title_bar(
                        Message::Drag,
                        (!pending).then_some(Message::Close)
                    ),
                    setup.view(pending).map(Message::Setup),
                ]
                .into(),
                None,
                |_| Message::Sent,
            );
        }
        let body = match self.page {
            Page::About => super::workspace::identity(
                &self.version,
                self.desktop_mode,
                match session.pending {
                    Some(
                        Pending::Save
                        | Pending::PickMascot
                        | Pending::Apps { .. }
                        | Pending::Support(_)
                        | Pending::Setup,
                    ) => None,
                    Some(Pending::Update) | None => self.updates.as_ref().map(|updates| {
                        updates
                            .details(session.has_changes() || session.draft.editing_color())
                    }),
                },
            ),
            Page::Support => {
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
                    iced::widget::column![super::workspace::fixed_strip(back), tools]
                        .spacing(12)
                        .into()
                }
            }
            _ => self.preferences(session),
        };
        // A new page must not inherit a previous scroll offset or focused row.
        let body = interaction::scope(self.page, body);
        let panel = if self.confirm_close.is_some() {
            Some(settings::discard_changes(
                ACTIVE_SETTINGS_PAGE,
                Message::CancelClose,
                Message::DiscardAndClose,
            ))
        } else if self.support.confirming() {
            self.support.panel(Message::Support)
        } else {
            session.draft.panel(Message::Edit)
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
