/// Decodes printable UTF-16 input incrementally, resetting at interaction boundaries.
#[derive(Clone, Debug, Default)]
pub struct Utf16TextInput {
    pending_high_surrogate: Option<u16>,
}

impl Utf16TextInput {
    pub fn push(&mut self, unit: u16) -> Option<char> {
        if (0xD800..=0xDBFF).contains(&unit) {
            self.pending_high_surrogate = Some(unit);
            None
        } else if (0xDC00..=0xDFFF).contains(&unit) {
            self.pending_high_surrogate.take().and_then(|high| {
                char::decode_utf16([high, unit]).next().and_then(Result::ok)
            })
        } else {
            self.pending_high_surrogate = None;
            char::from_u32(u32::from(unit)).filter(|character| !character.is_control())
        }
    }

    pub fn reset(&mut self) {
        self.pending_high_surrogate = None;
    }
}
