//! Bytes in JSON as Postgres writes them: `\x` and two digits each.

use serde::{Deserialize, Deserializer, Serializer};

use crate::hex;

pub fn to_text(bytes: &[u8]) -> String {
    format!("\\x{}", hex(bytes))
}

pub fn from_text(text: &str) -> Option<Vec<u8>> {
    let digits = text.strip_prefix("\\x")?.as_bytes();
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    let digit = |byte: u8| char::from(byte).to_digit(16);
    digits
        .chunks(2)
        .map(|pair| u8::try_from(digit(pair[0])? << 4 | digit(pair[1])?).ok())
        .collect()
}

pub(crate) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&to_text(bytes))
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(source: D) -> Result<Vec<u8>, D::Error> {
    let text = String::deserialize(source)?;
    from_text(&text).ok_or_else(|| serde::de::Error::custom("not bytes"))
}

pub(crate) mod option {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::bytea::{from_text, to_text};

    #[expect(clippy::ref_option, reason = "serde passes a reference to the field")]
    pub(crate) fn serialize<S: Serializer>(
        bytes: &Option<Vec<u8>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match bytes {
            Some(bytes) => serializer.serialize_some(&to_text(bytes)),
            None => serializer.serialize_none(),
        }
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        source: D,
    ) -> Result<Option<Vec<u8>>, D::Error> {
        let Some(text) = Option::<String>::deserialize(source)? else {
            return Ok(None);
        };
        let bytes = from_text(&text).ok_or_else(|| serde::de::Error::custom("not bytes"))?;
        Ok(Some(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_round_trip_and_nothing_else_reads() {
        assert_eq!(to_text(&[0, 171]), "\\x00ab");
        assert_eq!(from_text("\\x00AB"), Some(vec![0, 171]));
        for text in ["00ab", "\\x0", "\\x+1", "\\xzz"] {
            assert_eq!(from_text(text), None, "{text}");
        }
    }
}
