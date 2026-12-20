mod thumbnails;

use std::path::Path;
use std::sync::mpsc::TrySendError;

use lotus_core::application::ApplicationCatalogSnapshot;
use lotus_core::dock::DockItem;
use lotus_core::settings::{
    ApplicationIconOverride, DockSettings, merge_application_icon_overrides,
};
use lotus_settings_protocol::{
    APP_QUERY_LIMIT, APP_THUMBNAIL_SIDE, AppIssue, AppPage, AppRequest, AppRow,
    AppThumbnails, Reply,
};
use lotus_windows::applications::activation::foreground_owner;
use lotus_windows::assets::icon_hydrator::{
    HydratedSettingsIcon, SettingsIconRequest, SettingsIconTarget,
};
use lotus_windows::diagnostics::record_message;

use self::thumbnails::ThumbnailBatch;
use super::applications::{
    SettingsApplicationRecord, application_icon_source, application_records,
};
use super::pickers::pick_application_icon;
use super::window::SettingsReplies;

const PAGE_SIZE: usize = 8;
const NAME_LIMIT: usize = 80;

#[derive(Default)]
pub(super) struct AppDraft {
    baseline: Vec<ApplicationIconOverride>,
    draft: Vec<ApplicationIconOverride>,
    rows: Vec<(u64, SettingsApplicationRecord)>,
    next_key: u64,
    page: u16,
    has_next: bool,
    focused: bool,
    focus_request: Option<(u64, SettingsApplicationRecord)>,
    thumbnails: ThumbnailBatch,
}

impl AppDraft {
    pub(super) fn request(
        &mut self,
        request: AppRequest,
        settings: &DockSettings,
        catalog: &ApplicationCatalogSnapshot,
        items: &[DockItem],
        directory: &Path,
        child: u32,
    ) -> Option<AppIssue> {
        let current = &settings.application_icon_overrides;
        if &self.baseline != current {
            self.draft = self.merged(current);
            self.baseline.clone_from(current);
        }
        match request {
            AppRequest::List { query, page } => {
                self.list(application_records(catalog, items, settings), &query, page);
                None
            }
            AppRequest::ChooseIcon(key) => self.choose(key, child, directory).err(),
            AppRequest::RestoreIcon(key) => self.restore(key).err(),
            AppRequest::Focus(key) => self.focus(key).err(),
            AppRequest::Revert => {
                self.saved(current);
                None
            }
        }
    }

    pub(super) fn page(&self, issue: Option<AppIssue>) -> AppPage {
        AppPage {
            revision: self.thumbnails.revision(),
            page: self.page,
            has_next: self.has_next,
            focused: self.focused,
            rows: self
                .rows
                .iter()
                .map(|(key, record)| self.row(*key, record))
                .collect(),
            dirty: self.dirty(),
            issue,
        }
    }

    pub(super) fn reveal(
        &mut self,
        record: &SettingsApplicationRecord,
        replies: &SettingsReplies,
    ) -> bool {
        let key = self.next_key + 1;
        match replies.try_send(Reply::OpenApp(key)) {
            Ok(()) => {
                self.next_key = key;
                self.focus_request = Some((key, record.clone()));
                true
            }
            Err(TrySendError::Full(_)) => true,
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    fn focus(&mut self, key: u64) -> Result<(), AppIssue> {
        let Some((request, _)) = &self.focus_request else {
            return Err(AppIssue::SelectionExpired);
        };
        if *request != key {
            return Err(AppIssue::SelectionExpired);
        }
        let (_, record) = self
            .focus_request
            .take()
            .expect("focus request was validated");
        self.page = 0;
        self.has_next = false;
        self.focused = true;
        self.rows = vec![(key, record)];
        Ok(())
    }

    pub(super) fn request_thumbnails(
        &mut self,
        session: u64,
        catalog: &ApplicationCatalogSnapshot,
        items: &[DockItem],
    ) -> Vec<SettingsIconRequest> {
        let revision = self.thumbnails.begin();
        self.rows
            .iter()
            .filter_map(|(key, record)| {
                let identity = record.application_identity();
                let custom = self
                    .draft
                    .iter()
                    .find(|entry| entry.matches_identity(&identity));
                let source = application_icon_source(catalog, items, &record.id)
                    .map(|(_, source)| source);
                if source.is_none() && custom.is_none() {
                    return None;
                }
                self.thumbnails.expect(*key);
                Some(SettingsIconRequest {
                    target: SettingsIconTarget { session, row: *key },
                    identity: record.id.clone(),
                    icon_source: source.unwrap_or_default().into(),
                    custom_image_path: custom.map(|entry| (&entry.image_path).into()),
                    pixel_size: APP_THUMBNAIL_SIDE,
                    settings_revision: revision,
                })
            })
            .collect()
    }

    pub(super) fn thumbnail(&mut self, row: u64, result: HydratedSettingsIcon) {
        self.thumbnails.receive(row, result);
    }

    pub(super) fn drain_thumbnails(&mut self) -> Option<AppThumbnails> {
        self.thumbnails.drain()
    }

    pub(super) fn dirty(&self) -> bool {
        self.draft != self.baseline
    }

    pub(super) fn merged(
        &self,
        current: &[ApplicationIconOverride],
    ) -> Vec<ApplicationIconOverride> {
        merge_application_icon_overrides(&self.baseline, &self.draft, current)
    }

    pub(super) fn saved(&mut self, current: &[ApplicationIconOverride]) {
        self.baseline = current.to_vec();
        self.draft.clone_from(&self.baseline);
    }

    fn list(
        &mut self,
        mut records: Vec<SettingsApplicationRecord>,
        query: &str,
        page: u16,
    ) {
        self.focused = false;
        let query = query.chars().take(APP_QUERY_LIMIT).collect::<String>();
        let query = query.trim().to_lowercase();
        if !query.is_empty() {
            records.retain(|record| record.name.to_lowercase().contains(&query));
        }
        let last_page = records.len().saturating_sub(1) / PAGE_SIZE;
        self.page = page.min(u16::try_from(last_page).unwrap_or(u16::MAX));
        let start = usize::from(self.page) * PAGE_SIZE;
        self.has_next = self.page != u16::MAX && records.len() > start + PAGE_SIZE;
        self.rows.clear();
        for record in records.into_iter().skip(start).take(PAGE_SIZE) {
            self.next_key += 1;
            self.rows.push((self.next_key, record));
        }
    }

    fn choose(&mut self, key: u64, child: u32, directory: &Path) -> Result<(), AppIssue> {
        let record = self.record(key)?;
        let owner = foreground_owner(child).ok_or(AppIssue::PickerUnavailable)?;
        let picked = pick_application_icon(record, owner, directory).map_err(|error| {
            record_message("settings.app_icon", &error);
            AppIssue::ImportFailed
        })?;
        if let Some(override_) = picked {
            ApplicationIconOverride::upsert(&mut self.draft, override_);
        }
        Ok(())
    }

    fn restore(&mut self, key: u64) -> Result<(), AppIssue> {
        let record = self.record(key)?;
        let id = record.id.clone();
        let identity = record.application_identity();
        ApplicationIconOverride::remove(&mut self.draft, &id, Some(&identity));
        Ok(())
    }

    fn record(&self, key: u64) -> Result<&SettingsApplicationRecord, AppIssue> {
        self.rows
            .iter()
            .find_map(|(candidate, record)| (*candidate == key).then_some(record))
            .ok_or(AppIssue::SelectionExpired)
    }

    fn row(&self, key: u64, record: &SettingsApplicationRecord) -> AppRow {
        let name = record
            .name
            .chars()
            .filter(|character| !character.is_control())
            .take(NAME_LIMIT)
            .collect();
        let identity = record.application_identity();
        let customized = self
            .draft
            .iter()
            .any(|entry| entry.matches_identity(&identity));
        AppRow {
            key,
            name,
            customized,
        }
    }
}
