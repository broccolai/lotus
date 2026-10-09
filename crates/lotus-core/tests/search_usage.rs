use lotus_core::search::{ApplicationEntry, SearchCatalog, SearchUsage};

fn profile(name: &str, arguments: Option<&str>) -> ApplicationEntry {
    ApplicationEntry::new(name, "C:\\apps\\browser.exe", None).with_arguments(arguments)
}

#[test]
fn launching_one_profile_does_not_promote_every_profile_of_the_same_executable() {
    let personal = profile("Personal", Some("--profile personal"));
    let work = profile("Work", Some("--profile work"));
    let mut usage = SearchUsage::default();
    usage.record_launch(&work);
    let catalog = SearchCatalog::new([personal, work]);
    assert_eq!(catalog.search_with_usage("", 2, &usage)[0].name, "Work");
}

#[test]
fn profile_history_survives_serialization_without_merging_argument_case() {
    let lower = profile("Lower", Some("--profile work"));
    let upper = profile("Upper", Some("--profile Work"));
    let mut usage = SearchUsage::default();
    usage.record_launch(&upper);
    usage.record_launch(&lower);
    usage.record_launch(&upper);
    let source = usage.to_json().unwrap();
    let usage = SearchUsage::from_json(&source).unwrap();
    let data: serde_json::Value = serde_json::from_str(&source).unwrap();
    assert_eq!(data["entries"].as_array().unwrap().len(), 2);
    let catalog = SearchCatalog::new([lower, upper]);
    assert_eq!(catalog.search_with_usage("", 2, &usage)[0].name, "Upper");
}

#[test]
fn legacy_history_remains_readable_and_only_promotes_the_default_launch() {
    let source = r#"{"sequence":7,"entries":[{"target":"C:\\APPS\\BROWSER.EXE","launches":4,"lastUsed":7}]}"#;
    let usage = SearchUsage::from_json(source).unwrap();
    let catalog = SearchCatalog::new([
        profile("Work", Some("--profile work")),
        profile("Default", None),
    ]);
    assert_eq!(catalog.search_with_usage("", 2, &usage)[0].name, "Default");
    let usage = SearchUsage::from_json(&usage.to_json().unwrap()).unwrap();
    assert_eq!(catalog.search_with_usage("", 2, &usage)[0].name, "Default");
}

#[test]
fn loading_history_merges_only_identical_normalized_launches() {
    let source = r#"{"sequence":1,"entries":[
        {"target":" C:\\APPS\\BROWSER.EXE ","arguments":" --profile work ","launches":2,"lastUsed":5},
        {"target":"c:\\apps\\browser.exe","arguments":"--profile work","launches":3,"lastUsed":3},
        {"target":"c:\\apps\\browser.exe","arguments":"--profile home","launches":4,"lastUsed":4}
    ]}"#;
    let usage = SearchUsage::from_json(source).unwrap();
    let data: serde_json::Value = serde_json::from_str(&usage.to_json().unwrap()).unwrap();
    assert_eq!(data["sequence"], 5);
    assert_eq!(data["entries"].as_array().unwrap().len(), 2);
    assert_eq!(data["entries"][0]["launches"], 5);
    assert_eq!(data["entries"][0]["arguments"], "--profile work");
}

#[test]
fn profiles_share_the_bounded_history_budget() {
    let mut usage = SearchUsage::default();
    for index in 0..65 {
        usage.record_launch(&profile("Browser", Some(&format!("--profile {index}"))));
    }
    let data: serde_json::Value = serde_json::from_str(&usage.to_json().unwrap()).unwrap();
    let entries = data["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 64);
    assert!(
        entries
            .iter()
            .all(|entry| entry["arguments"] != "--profile 0")
    );
}
