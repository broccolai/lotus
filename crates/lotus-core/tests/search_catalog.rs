use lotus_core::application::{
    ApplicationKey, ApplicationPresentationIcon, LaunchSpec, RegisteredApplication,
};
use lotus_core::dock::DockItem;
use lotus_core::search::{
    ApplicationEntry, ApplicationSource, InstalledLauncher, compose_catalog,
};

fn item(name: &str, pinned: bool) -> DockItem {
    let target = format!(r"C:\Apps\{name}.exe");
    let key =
        ApplicationKey::from_launch_fallback(&LaunchSpec::new(&target, None).unwrap());
    DockItem {
        application_key: key,
        id: name.to_owned(),
        display_name: name.to_owned(),
        launch_target: target.clone(),
        arguments: None,
        executable_path: target.clone(),
        icon_source: target.clone(),
        presentation_icon: ApplicationPresentationIcon::Source(target),
        app_user_model_id: None,
        is_pinned: pinned,
        pin_eligible: true,
        pin_source: None,
        windows: Vec::new(),
    }
}

fn application(item: &DockItem) -> RegisteredApplication {
    RegisteredApplication {
        key: item.application_key.clone(),
        id: item.id.clone(),
        name: item.display_name.clone(),
        launch: LaunchSpec::new(&item.launch_target, item.arguments.as_deref()).unwrap(),
        launch_aliases: Vec::new(),
        icon_source: item.icon_source.clone(),
        app_user_model_id: item.app_user_model_id.clone(),
        canonical_executables: vec![item.executable_path.clone()],
        executable_aliases: Vec::new(),
        provider_keys: Vec::new(),
        is_host_app: false,
    }
}

fn launcher(
    entry: ApplicationEntry,
    application: &RegisteredApplication,
) -> InstalledLauncher {
    let actual =
        LaunchSpec::new(&entry.launch_target, entry.invocation_arguments()).unwrap();
    let effective =
        LaunchSpec::new(&application.launch.target, entry.arguments.as_deref()).unwrap();
    InstalledLauncher {
        application_index: 0,
        entry,
        launch_aliases: vec![actual, effective],
    }
}

#[test]
fn pinned_entries_keep_their_launch_arguments_and_icon_sources() {
    let mut pinned = item("Profile", true);
    pinned.arguments = Some("--profile Other".to_owned());
    pinned.icon_source = r"C:\Icons\Profile.ico".to_owned();
    let catalog = compose_catalog(&[pinned], &[], &[], &[]);
    let entry = catalog
        .entries_for_management()
        .find(|entry| entry.name == "Profile")
        .unwrap();
    assert_eq!(entry.invocation_arguments(), Some("--profile Other"));
    assert_eq!(entry.icon_source, r"C:\Icons\Profile.ico");
    assert_eq!(entry.source, ApplicationSource::Pinned);
}

#[test]
fn running_apps_do_not_replace_their_installed_launchers() {
    let running = item("Tool", false);
    let installed = ApplicationEntry::new("Tool", r"C:\Start Menu\Tool.lnk", None);
    let catalog = compose_catalog(
        std::slice::from_ref(&running),
        &[application(&running)],
        &[launcher(installed, &application(&running))],
        &[],
    );
    let entry = catalog
        .entries_for_management()
        .find(|entry| entry.name == "Tool")
        .unwrap();
    assert_eq!(entry.launch_target, r"C:\Start Menu\Tool.lnk");
    assert_eq!(entry.source, ApplicationSource::Installed);
}

#[test]
fn pinned_aliases_replace_duplicate_installed_shortcuts() {
    let pinned = item("Tool", true);
    let installed = ApplicationEntry::new("Tool", r"C:\Start Menu\Tool.lnk", None);
    let catalog = compose_catalog(
        std::slice::from_ref(&pinned),
        &[application(&pinned)],
        &[launcher(installed, &application(&pinned))],
        &[],
    );
    let matches = catalog.search("Tool", 10);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].launch_target, pinned.launch_target);
}

#[test]
fn hidden_windows_executable_names_remain_searchable_but_leave_the_default_page() {
    let mut tool = item("Tool", false);
    tool.executable_path = r"C:\Apps\Different.exe".to_owned();
    let installed = ApplicationEntry::new("Tool", "shell:Tool", None);
    let catalog = compose_catalog(
        &[],
        &[application(&tool)],
        &[launcher(installed, &application(&tool))],
        &[r"C:\Other\Tool.exe".to_owned()],
    );
    assert!(
        catalog
            .search("", 10)
            .iter()
            .all(|entry| entry.name != "Tool")
    );
    assert_eq!(catalog.search("Tool", 10).len(), 1);
}

fn registered_item() -> DockItem {
    let mut tool = item("Tool", true);
    tool.application_key = ApplicationKey::Registered("com.example.tool".into());
    tool.app_user_model_id = Some("com.example.tool".into());
    tool
}

#[test]
fn a_pinned_profile_does_not_hide_the_registered_default_launcher() {
    let mut pinned = registered_item();
    let registered = application(&pinned);
    pinned.arguments = Some("--profile Other".into());
    let installed = ApplicationEntry::new("Tool", r"C:\Start Menu\Tool.lnk", None)
        .with_app_user_model_id("com.example.tool");
    let catalog = compose_catalog(
        &[pinned],
        std::slice::from_ref(&registered),
        &[launcher(installed, &registered)],
        &[],
    );
    let matches = catalog.search("Tool", 10);
    assert_eq!(matches.len(), 2);
    assert!(
        matches
            .iter()
            .any(|entry| entry.invocation_arguments().is_none())
    );
    assert!(
        matches
            .iter()
            .any(|entry| entry.invocation_arguments() == Some("--profile Other"))
    );
}

#[test]
fn embedded_shortcut_arguments_keep_a_different_pinned_profile_distinct() {
    let mut pinned = registered_item();
    let registered = application(&pinned);
    pinned.arguments = Some("--profile Other".into());
    let installed = ApplicationEntry::new("Tool", r"C:\Start Menu\Tool.lnk", None)
        .with_app_user_model_id("com.example.tool")
        .with_embedded_arguments(Some("--profile Default"));
    let catalog = compose_catalog(
        &[pinned],
        std::slice::from_ref(&registered),
        &[launcher(installed, &registered)],
        &[],
    );
    let matches = catalog.search("Tool", 10);
    assert_eq!(matches.len(), 2);
    let installed = matches
        .iter()
        .find(|entry| entry.source == ApplicationSource::Installed)
        .unwrap();
    assert_eq!(installed.arguments.as_deref(), Some("--profile Default"));
    assert_eq!(installed.invocation_arguments(), None);
}

#[test]
fn a_pin_with_the_same_embedded_profile_replaces_its_installed_alias() {
    let mut pinned = registered_item();
    let registered = application(&pinned);
    pinned.arguments = Some(" --profile Default ".into());
    let installed = ApplicationEntry::new("Tool", r"C:\Start Menu\Tool.lnk", None)
        .with_app_user_model_id("com.example.tool")
        .with_embedded_arguments(Some("--profile Default"));
    let catalog = compose_catalog(
        &[pinned],
        std::slice::from_ref(&registered),
        &[launcher(installed, &registered)],
        &[],
    );
    let matches = catalog.search("Tool", 10);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].source, ApplicationSource::Pinned);
    assert_eq!(matches[0].invocation_arguments(), Some("--profile Default"));
}

#[test]
fn pinning_the_same_shortcut_keeps_its_embedded_arguments_implicit() {
    let mut pinned = registered_item();
    pinned.launch_target = r"C:\Start Menu\Tool.lnk".into();
    let registered = application(&pinned);
    let installed = ApplicationEntry::new("Tool", &pinned.launch_target, None)
        .with_app_user_model_id("com.example.tool")
        .with_embedded_arguments(Some("--profile Default"));
    let catalog = compose_catalog(
        &[pinned],
        std::slice::from_ref(&registered),
        &[launcher(installed, &registered)],
        &[],
    );
    let matches = catalog.search("Tool", 10);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].source, ApplicationSource::Pinned);
    assert_eq!(matches[0].invocation_arguments(), None);
}
