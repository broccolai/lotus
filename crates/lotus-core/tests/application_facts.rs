use lotus_core::application::{
    LaunchSpec, ObservedProperty, WindowApplicationFacts, WindowApplicationFactsObservation,
};

fn profile(name: &str) -> LaunchSpec {
    LaunchSpec::new("browser.exe", Some(&format!("--profile={name}"))).unwrap()
}

fn existing_facts() -> WindowApplicationFacts {
    WindowApplicationFacts {
        window_app_user_model_id: Some("Browser.Work".to_owned()),
        process_app_user_model_id: Some("Browser".to_owned()),
        relaunch: Some(profile("work")),
        display_name: Some("Work".to_owned()),
        icon_resource: Some("work.ico".to_owned()),
        prevent_pinning: true,
    }
}

#[test]
fn late_properties_replace_an_initially_empty_observation() {
    let mut facts = WindowApplicationFacts::default();
    WindowApplicationFactsObservation::default().apply_to(&mut facts);
    WindowApplicationFactsObservation {
        window_app_user_model_id: ObservedProperty::Value(Some("Browser.Work".to_owned())),
        relaunch: ObservedProperty::Value(Some(profile("work"))),
        display_name: ObservedProperty::Value(Some("Work".to_owned())),
        icon_resource: ObservedProperty::Value(Some("work.ico".to_owned())),
        prevent_pinning: ObservedProperty::Value(true),
    }
    .apply_to(&mut facts);

    let mut expected = existing_facts();
    expected.process_app_user_model_id = None;
    assert_eq!(facts, expected);
}

#[test]
fn failed_reads_preserve_the_last_observed_properties() {
    let mut facts = existing_facts();
    WindowApplicationFactsObservation::default().apply_to(&mut facts);
    assert_eq!(facts, existing_facts());
}

#[test]
fn removed_properties_clear_cached_values_and_restore_pinning() {
    let mut facts = existing_facts();
    WindowApplicationFactsObservation {
        window_app_user_model_id: ObservedProperty::Value(None),
        relaunch: ObservedProperty::Value(None),
        display_name: ObservedProperty::Value(None),
        icon_resource: ObservedProperty::Value(None),
        prevent_pinning: ObservedProperty::Value(false),
    }
    .apply_to(&mut facts);

    assert_eq!(
        facts,
        WindowApplicationFacts {
            process_app_user_model_id: Some("Browser".to_owned()),
            ..WindowApplicationFacts::default()
        }
    );
}

#[test]
fn profile_changes_apply_independently_of_failed_presentation_reads() {
    let mut facts = existing_facts();
    WindowApplicationFactsObservation {
        window_app_user_model_id: ObservedProperty::Value(Some(
            "Browser.Personal".to_owned(),
        )),
        relaunch: ObservedProperty::Value(Some(profile("personal"))),
        prevent_pinning: ObservedProperty::Value(false),
        ..WindowApplicationFactsObservation::default()
    }
    .apply_to(&mut facts);

    let mut expected = existing_facts();
    expected.window_app_user_model_id = Some("Browser.Personal".to_owned());
    expected.relaunch = Some(profile("personal"));
    expected.prevent_pinning = false;
    assert_eq!(facts, expected);
}
