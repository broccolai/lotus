use lotus_core::application::{
    ApplicationKey, ApplicationPresentationIcon, LaunchSpec, RegisteredApplication,
};
use lotus_core::dock::DockItem;
use lotus_core::launcher_model::{LauncherModel, SelectionMove};
use lotus_core::search::{
    ApplicationEntry, InstalledCatalog, InstalledCatalogCandidate, InstalledLauncher,
    SearchCatalog, compose_catalog,
};

fn candidate(
    entry: ApplicationEntry,
    effective_launch: LaunchSpec,
    preference: u8,
) -> InstalledCatalogCandidate {
    let launch =
        LaunchSpec::new(&entry.launch_target, entry.invocation_arguments()).unwrap();
    let key = entry.app_user_model_id.as_ref().map_or_else(
        || ApplicationKey::from_launch_fallback(&effective_launch),
        |id| ApplicationKey::Registered(id.to_lowercase()),
    );
    InstalledCatalogCandidate {
        application: RegisteredApplication {
            key,
            id: entry
                .app_user_model_id
                .clone()
                .unwrap_or_else(|| effective_launch.signature()),
            name: entry.name.clone(),
            launch,
            launch_aliases: vec![effective_launch.clone()],
            icon_source: entry.icon_source.clone(),
            app_user_model_id: entry.app_user_model_id.clone(),
            canonical_executables: vec![effective_launch.target.clone()],
            executable_aliases: vec!["tool.exe".into()],
            provider_keys: Vec::new(),
            is_host_app: false,
        },
        search_entry: entry,
        effective_launch,
        preference,
    }
}

fn profile(name: &str, arguments: Option<&str>) -> InstalledCatalogCandidate {
    candidate(
        ApplicationEntry::new(name, format!(r"C:\Start Menu\{name}.lnk"), None)
            .with_app_user_model_id("com.example.tool")
            .with_embedded_arguments(arguments),
        LaunchSpec::new(r"C:\Apps\Tool.exe", arguments).unwrap(),
        1,
    )
}

fn search(catalog: &InstalledCatalog) -> SearchCatalog {
    compose_catalog(&[], &catalog.applications, &catalog.launchers, &[])
}

fn pin(
    application: &RegisteredApplication,
    target: &str,
    arguments: Option<&str>,
) -> DockItem {
    DockItem {
        application_key: application.key.clone(),
        id: application.id.clone(),
        display_name: "Tool Pin".into(),
        launch_target: target.into(),
        arguments: arguments.map(str::to_owned),
        executable_path: application.launch.target.clone(),
        icon_source: application.icon_source.clone(),
        presentation_icon: ApplicationPresentationIcon::Source(
            application.icon_source.clone(),
        ),
        app_user_model_id: application.app_user_model_id.clone(),
        is_pinned: true,
        pin_eligible: true,
        pin_source: None,
        windows: Vec::new(),
    }
}

#[test]
fn registered_profiles_keep_individual_launchers_and_one_runtime_group() {
    let catalog = InstalledCatalog::new(&[
        profile("Tool Default", None),
        profile("Tool Work", Some("--profile Work")),
        profile("Tool Personal", Some("--profile Personal")),
    ]);
    assert_eq!(catalog.applications.len(), 1);
    assert_eq!(catalog.launchers.len(), 3);
    assert_eq!(catalog.duplicate_merges, 2);
    assert_eq!(catalog.ambiguous_aliases, 0);
    assert!(
        catalog
            .launchers
            .iter()
            .all(|launcher| launcher.application_index == 0)
    );
    let composed = search(&catalog);
    let matches = composed.search("Tool", 10);
    assert_eq!(matches.len(), 3);
    let work = matches
        .iter()
        .find(|entry| entry.name == "Tool Work")
        .unwrap();
    assert_eq!(work.launch_target, r"C:\Start Menu\Tool Work.lnk");
    assert_eq!(work.arguments.as_deref(), Some("--profile Work"));
    assert_eq!(work.invocation_arguments(), None);
}

#[test]
fn duplicate_effective_launches_keep_the_preferred_shortcut() {
    let mut preferred = profile("Tool Preferred", Some("--profile Work"));
    preferred.preference = 0;
    let catalog = InstalledCatalog::new(&[
        profile("Tool Duplicate", Some("--profile Work")),
        preferred,
    ]);
    assert_eq!(catalog.applications.len(), 1);
    assert_eq!(catalog.launchers.len(), 1);
    assert_eq!(catalog.launchers[0].entry.name, "Tool Preferred");
    assert!(
        catalog.applications[0]
            .launch_aliases
            .iter()
            .any(|launch| launch.target == r"C:\Start Menu\Tool Duplicate.lnk")
    );
}

#[test]
fn registered_uri_payloads_remain_distinct_through_catalog_and_selection_refresh() {
    let entries = [
        ApplicationEntry::new("Tool First", "https://example.test/First", None)
            .with_app_user_model_id("com.example.tool"),
        ApplicationEntry::new("Tool Second", "https://example.test/first", None)
            .with_app_user_model_id("com.example.tool"),
    ];
    let make_catalog = |entries: &[ApplicationEntry]| {
        InstalledCatalog::new(
            &entries
                .iter()
                .map(|entry| {
                    candidate(
                        entry.clone(),
                        LaunchSpec::new(&entry.launch_target, None).unwrap(),
                        1,
                    )
                })
                .collect::<Vec<_>>(),
        )
    };
    let catalog = make_catalog(&entries);
    assert_eq!(catalog.applications.len(), 1);
    assert_eq!(catalog.launchers.len(), 2);
    assert_eq!(SearchCatalog::new(entries.clone()).len(), 2);
    let mut model = LauncherModel::new(10);
    model.reset(search(&catalog));
    model.insert_text("Tool");
    model.move_selection(SelectionMove::Next);
    let selected = model.selected_entry().unwrap().launch_target.clone();
    let refreshed = make_catalog(&[entries[1].clone(), entries[0].clone()]);
    model.replace_catalog(search(&refreshed));
    assert_eq!(model.selected_entry().unwrap().launch_target, selected);
}

#[test]
fn distinct_registered_ids_never_merge_through_a_shared_effective_launch() {
    let effective = LaunchSpec::new(r"C:\Apps\Tool.exe", None).unwrap();
    let catalog = InstalledCatalog::new(&[
        candidate(
            ApplicationEntry::new("First", "first.lnk", None)
                .with_app_user_model_id("com.first"),
            effective.clone(),
            1,
        ),
        candidate(
            ApplicationEntry::new("Second", "second.lnk", None)
                .with_app_user_model_id("com.second"),
            effective,
            1,
        ),
    ]);
    assert_eq!(catalog.applications.len(), 2);
    assert_eq!(catalog.launchers.len(), 2);
    assert_eq!(catalog.duplicate_merges, 0);
    assert_eq!(catalog.ambiguous_aliases, 1);
    assert_ne!(
        catalog.launchers[0].application_index,
        catalog.launchers[1].application_index
    );
}

#[test]
fn invalid_launcher_ownership_is_skipped_without_losing_valid_following_entries() {
    let catalog = InstalledCatalog::new(&[profile("Tool", None)]);
    let launchers = [
        InstalledLauncher {
            application_index: 9,
            entry: ApplicationEntry::new("Invalid", "invalid.exe", None),
            launch_aliases: Vec::new(),
        },
        catalog.launchers[0].clone(),
    ];
    let composed = compose_catalog(&[], &catalog.applications, &launchers, &[]);
    assert_eq!(composed.search("Tool", 10).len(), 1);
    assert_eq!(composed.search("Invalid", 10).len(), 0);
}

#[test]
fn pinning_a_registered_uri_keeps_other_payloads_searchable() {
    let first = "https://example.test/First";
    let second = "https://example.test/first";
    let catalog = InstalledCatalog::new(&[first, second].map(|target| {
        candidate(
            ApplicationEntry::new("Tool", target, None)
                .with_app_user_model_id("com.example.tool"),
            LaunchSpec::new(target, None).unwrap(),
            1,
        )
    }));
    let composed = compose_catalog(
        &[pin(&catalog.applications[0], first, None)],
        &catalog.applications,
        &catalog.launchers,
        &[],
    );
    let matches = composed.search("Tool", 10);
    assert_eq!(matches.len(), 2);
    assert!(matches.iter().any(|entry| entry.launch_target == second));
}

#[test]
fn a_pin_for_the_resolved_profile_keeps_the_default_and_other_profiles() {
    let catalog = InstalledCatalog::new(&[
        profile("Tool Default", None),
        profile("Tool Work", Some("--profile Work")),
        profile("Tool Personal", Some("--profile Personal")),
    ]);
    let composed = compose_catalog(
        &[pin(
            &catalog.applications[0],
            r"C:\Apps\Tool.exe",
            Some("--profile Work"),
        )],
        &catalog.applications,
        &catalog.launchers,
        &[],
    );
    let matches = composed.search("Tool", 10);
    assert_eq!(matches.len(), 3);
    assert!(matches.iter().any(|entry| entry.name == "Tool Default"));
    assert!(matches.iter().any(|entry| entry.name == "Tool Personal"));
    assert!(matches.iter().all(|entry| entry.name != "Tool Work"));
}

#[test]
fn a_pin_for_a_discarded_duplicate_alias_replaces_its_equivalent_launcher() {
    let mut preferred = profile("Tool Preferred", Some("--profile Work"));
    preferred.preference = 0;
    let catalog = InstalledCatalog::new(&[
        profile("Tool Duplicate", Some("--profile Work")),
        preferred,
    ]);
    let composed = compose_catalog(
        &[pin(
            &catalog.applications[0],
            r"C:\Start Menu\Tool Duplicate.lnk",
            None,
        )],
        &catalog.applications,
        &catalog.launchers,
        &[],
    );
    let matches = composed.search("Tool", 10);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].name, "Tool Pin");
    assert_eq!(matches[0].invocation_arguments(), None);
}
