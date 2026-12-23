//! Reading a command's JSON arguments.

use serde_json::Value;

use crate::Failure;

pub(crate) struct Args<'a>(pub &'a Value);

impl Args<'_> {
    pub fn text(&self, name: &str) -> Result<String, Failure> {
        self.0[name]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| missing(name))
    }

    /// Text the user typed, which may not be blank.
    pub fn filled(&self, name: &str, what: &str) -> Result<String, Failure> {
        let text = self.text(name)?.trim().to_owned();
        if text.is_empty() {
            return Err(Failure::new(format!("Enter {what}.")));
        }
        Ok(text)
    }

    pub fn flag(&self, name: &str) -> Result<bool, Failure> {
        self.0[name].as_bool().ok_or_else(|| missing(name))
    }

    /// A whole number, or `None` if absent or null.
    pub fn number(&self, name: &str) -> Result<Option<u32>, Failure> {
        match &self.0[name] {
            Value::Null => Ok(None),
            value => value
                .as_u64()
                .and_then(|number| u32::try_from(number).ok())
                .map(Some)
                .ok_or_else(|| missing(name)),
        }
    }

    pub fn id(&self, name: &str) -> Result<Vec<u8>, Failure> {
        unhex(self.text(name)?.trim())
            .ok_or_else(|| Failure::new(format!("{name} is not a valid id")))
    }
}

fn missing(name: &str) -> Failure {
    Failure::new(format!("{name} is missing or not valid"))
}

pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|&[high, low]| {
            let digit = |byte: u8| char::from(byte).to_digit(16);
            u8::try_from(digit(high)? * 16 + digit(low)?).ok()
        })
        .collect()
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
