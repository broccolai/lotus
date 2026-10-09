use lotus_core::input::Utf16TextInput;

fn decode(input: &mut Utf16TextInput, units: impl IntoIterator<Item = u16>) -> String {
    units
        .into_iter()
        .filter_map(|unit| input.push(unit))
        .collect()
}

#[test]
fn typed_names_and_queries_preserve_supplementary_unicode() {
    let text = "Ångström 東京 🥦 𝄞 𐐀";
    assert_eq!(
        decode(&mut Utf16TextInput::default(), text.encode_utf16()),
        text
    );
}

#[test]
fn malformed_sequences_do_not_join_across_printable_text() {
    let mut input = Utf16TextInput::default();
    assert_eq!(
        decode(&mut input, [0xDC00, 0xD800, 0x41, 0xDC00, 0x61]),
        "Aa"
    );
    assert_eq!(decode(&mut input, [0xD800, 0xD83E, 0xDD66]), "🥦");
}

#[test]
fn reopening_an_interaction_discards_an_incomplete_character() {
    let mut input = Utf16TextInput::default();
    assert_eq!(input.push(0xD83E), None);
    input.reset();
    assert_eq!(input.push(0xDD66), None);
    assert_eq!(decode(&mut input, "fresh 🥦".encode_utf16()), "fresh 🥦");
}

#[test]
fn control_units_are_not_text_and_break_incomplete_characters() {
    let mut input = Utf16TextInput::default();
    assert_eq!(
        decode(&mut input, [0xD83E, 0x16, 0xDD66, 0x0D, 0x0A, 0x41]),
        "A"
    );
}
