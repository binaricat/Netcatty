//! Uncompressed Blink 21 / V8 15 JSON values, without the LevelDB record version.
use super::{MAX_CHAT, Result, ensure};
use serde_json::Value;

pub(super) fn encode(row: &Value, nodes: &mut usize) -> Result<Vec<u8>> {
    // Blink's trailer offset and size are zero: JSON has no host objects.
    let mut wire = vec![0xff, 21, 0xfe];
    wire.resize(15, 0);
    wire.extend_from_slice(&[0xff, 15]);
    value(&mut wire, row, 0, nodes)?;
    Ok(wire)
}

fn varint(wire: &mut Vec<u8>, mut n: usize) {
    while n >= 128 {
        wire.push((n as u8) | 128);
        n >>= 7;
    }
    wire.push(n as u8);
}

fn string(wire: &mut Vec<u8>, text: &str) -> Result<()> {
    // V8's S tag stores a byte-counted UTF-8 string, including for keys.
    wire.push(b'S');
    varint(wire, text.len());
    ensure(text.len() <= MAX_CHAT.saturating_sub(wire.len()))?;
    wire.extend_from_slice(text.as_bytes());
    Ok(())
}

fn value(wire: &mut Vec<u8>, row: &Value, depth: u8, nodes: &mut usize) -> Result<()> {
    ensure(depth < 40)?;
    *nodes = nodes.checked_sub(1).ok_or(())?;
    match row {
        Value::Null => wire.push(b'0'),
        Value::Bool(b) => wire.push(if *b { b'T' } else { b'F' }),
        Value::String(text) => string(wire, text)?,
        Value::Number(number) => {
            let n = number.as_f64().ok_or(())?;
            // Match blink::decode's safe-integer range; never silently round an ID.
            ensure(n.is_finite() && (number.is_f64() || n.abs() < 9_007_199_254_740_992.0))?;
            wire.push(b'N');
            wire.extend_from_slice(&n.to_le_bytes());
        }
        Value::Array(items) => {
            ensure(items.len() <= *nodes)?;
            wire.push(b'A');
            varint(wire, items.len());
            for item in items {
                value(wire, item, depth + 1, nodes)?;
            }
            wire.extend_from_slice(b"$\0"); // No extra array properties.
            varint(wire, items.len());
        }
        Value::Object(fields) => {
            ensure(fields.len() <= *nodes)?;
            wire.push(b'o');
            for (key, item) in fields {
                string(wire, key)?;
                value(wire, item, depth + 1, nodes)?;
            }
            wire.push(b'{');
            varint(wire, fields.len());
        }
    }
    ensure(wire.len() <= MAX_CHAT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::desktop::indexed_db::blink;
    use serde_json::json;

    fn encode(row: &Value) -> Result<Vec<u8>> {
        super::encode(row, &mut 500_000)
    }

    #[test]
    fn v8_utf8_keys_and_millisecond_timestamps() {
        // The bytes after the Blink header can be read by Node's v8.deserialize.
        let row = json!({"猫": ["😀", 1_700_000_000_123_u64]});
        let wire = encode(&row).unwrap();
        assert_eq!(
            &wire[15..],
            b"\xff\x0foS\x03\xe7\x8c\xabA\x02S\x04\xf0\x9f\x98\x80N\0\xb0\x87V\xfe\xbcxB$\0\x02{\x01"
        );
    }

    #[test]
    fn chat_round_trips_through_blink() {
        let row = json!({
            "id": "session", "updatedAt": 1_700_000_000_123_u64,
            "messages": [{"text": "猫😀\0".repeat(40), "meta": [null, true, false, -3, 0.5, {}, []]}]
        });
        let wire = encode(&row).unwrap();
        let mut limit = wire.len();
        let decoded = blink::decode(&wire, &mut limit, &mut 500_000, MAX_CHAT).unwrap();
        assert_eq!(decoded, row);
        assert_eq!(limit, 0);
    }

    #[test]
    fn rejects_unsafe_integers_and_excessive_nesting_or_size() {
        assert!(encode(&Value::from(9_007_199_254_740_993_u64)).is_err());
        let mut row = Value::Null;
        for _ in 0..39 {
            row = Value::Array(vec![row]);
        }
        assert!(encode(&row).is_ok());
        assert!(encode(&Value::Array(vec![row])).is_err());
        assert!(encode(&Value::String("x".repeat(MAX_CHAT))).is_err());
    }
}
