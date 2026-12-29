//! Strict JSON subset of Chromium's Blink 21 / V8 15–16 structured clone.
//! Only completed object references and arrays without holes can become JSON.
use super::*;

fn string(input: &mut &[u8], tag: u8) -> Result<String> {
    let bytes = sized(input)?;
    match tag {
        b'"' if bytes.is_ascii() => Ok(String::from_utf8(bytes.to_owned()).map_err(|_| ())?),
        b'"' => Ok(bytes.iter().copied().map(char::from).collect()),
        b'S' => String::from_utf8(bytes.to_vec()).map_err(|_| ()),
        b'c' => utf16(bytes, u16::from_le_bytes),
        _ => Err(()),
    }
}

fn tag(input: &mut &[u8]) -> Result<u8> {
    let value = byte(input)?;
    if value == 0 {
        byte(input)
    } else {
        Ok(value)
    }
}

struct References<'a> {
    objects: Vec<Option<&'a [u8]>>,
    remaining: usize,
}

fn value<'a>(
    input: &mut &'a [u8],
    depth: u8,
    nodes: &mut usize,
    refs: &mut References<'a>,
    replay: bool,
) -> Result<Value> {
    ensure(depth < 40)?;
    *nodes = nodes.checked_sub(1).ok_or(())?;
    let start = *input;
    let kind = tag(input)?;
    // V8 numbers containers before their children. An unfinished slot is a cycle.
    let slot = (!replay && matches!(kind, b'o' | b'A' | b'a')).then(|| {
        refs.objects.push(None);
        refs.objects.len() - 1
    });
    let result = match kind {
        b'^' => {
            let mut body = refs
                .objects
                .get(varint(input)?)
                .copied()
                .flatten()
                .ok_or(())?;
            refs.remaining = refs.remaining.checked_sub(body.len()).ok_or(())?;
            let item = value(&mut body, depth + 1, nodes, refs, true)?;
            ensure(body.is_empty())?;
            item
        }
        b'o' => {
            let mut map = serde_json::Map::new();
            loop {
                let kind = tag(input)?;
                if kind == b'{' {
                    break;
                }
                let key = string(input, kind)?;
                // Only the native importer can issue a reference to a profile file.
                ensure(key != "localAttachment")?;
                let item = value(input, depth + 1, nodes, refs, replay)?;
                ensure(map.insert(key, item).is_none())?;
            }
            ensure(varint(input)? == map.len())?;
            Value::Object(map)
        }
        b'A' | b'a' => {
            let len = varint(input)?;
            ensure(len <= *nodes && len <= input.len())?;
            let mut items = Vec::new();
            for index in 0..len {
                // structuredClone may use sparse encoding even for a dense array.
                if kind == b'a' {
                    match tag(input)? {
                        b'I' => ensure(varint(input)? == index * 2)?,
                        b'U' => ensure(varint(input)? == index)?,
                        _ => return Err(()),
                    }
                }
                items.push(value(input, depth + 1, nodes, refs, replay)?);
            }
            let (end, count) = if kind == b'a' { (b'@', len) } else { (b'$', 0) };
            ensure(byte(input)? == end && varint(input)? == count && varint(input)? == len)?;
            Value::Array(items)
        }
        kind @ (b'"' | b'c' | b'S') => Value::String(string(input, kind)?),
        b'T' => Value::Bool(true),
        b'F' => Value::Bool(false),
        b'0' | b'_' => Value::Null,
        b'I' => {
            let n = u32::try_from(varint(input)?).map_err(|_| ())?;
            Value::from(((n >> 1) as i32) ^ -((n & 1) as i32))
        }
        b'U' => Value::from(u32::try_from(varint(input)?).map_err(|_| ())?),
        b'N' => {
            let n = f64::from_le_bytes(array(input)?);
            ensure(n.is_finite())?;
            if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
                Value::from(n as i64)
            } else {
                Value::from(n)
            }
        }
        _ => return Err(()),
    };
    if let Some(slot) = slot {
        refs.objects[slot] = Some(&start[..start.len() - input.len()]);
    }
    Ok(result)
}

pub(super) fn expanded_size(bytes: &[u8]) -> Result<usize> {
    if let Some(body) = bytes.strip_prefix(&[0xff, 0x11, 2]) {
        return snap::raw::decompress_len(body).map_err(|_| ());
    }
    ensure(bytes.starts_with(&[0xff, 21, 0xfe]) && matches!(bytes.get(15..17), Some([0xff, 15 | 16])))?;
    Ok(bytes.len())
}

pub(super) fn decode(
    bytes: &[u8],
    limit: &mut usize,
    nodes: &mut usize,
    max: usize,
) -> Result<Value> {
    let expanded;
    let mut wire = if let Some(body) = bytes.strip_prefix(&[0xff, 0x11, 2]) {
        let size = snap::raw::decompress_len(body).map_err(|_| ())?;
        ensure(size <= max && size <= *limit)?;
        expanded = snap::raw::Decoder::new()
            .decompress_vec(body)
            .map_err(|_| ())?;
        expanded.as_slice()
    } else {
        bytes
    };
    *limit = limit.checked_sub(wire.len()).ok_or(())?;
    let mut header = [0; 15];
    header[..3].copy_from_slice(&[0xff, 21, 0xfe]);
    ensure(take(&mut wire, 15)? == header)?;
    ensure(byte(&mut wire)? == 0xff && matches!(byte(&mut wire)?, 15 | 16))?;
    let budget = (*limit).min(max.checked_sub(wire.len()).ok_or(())?);
    let mut refs = References {
        objects: Vec::new(),
        remaining: budget,
    };
    let row = value(&mut wire, 0, nodes, &mut refs, false);
    *limit -= budget - refs.remaining;
    ensure(wire.is_empty())?;
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &[u8], nodes: usize) -> Result<Value> {
        let mut wire = vec![0xff, 21, 0xfe];
        wire.resize(15, 0);
        wire.extend_from_slice(&[0xff, 15]);
        wire.extend_from_slice(body);
        decode(&wire, &mut 4096, &mut { nodes }, 4096)
    }

    #[test]
    fn shared_and_cloned_chat_fields_survive() {
        // V8 serialize({future, messages:[{future: sharedOrCloned}]}).
        for suffix in [
            b"^\x01".as_slice(),
            b"o\x22\x06nesteda\x03I\0FI\x020I\x04\0c\x02+s@\x03\x03{\x01",
        ] {
            let body = [b"o\x22\x06futureo\x22\x06nestedA\x03F0c\x02+s$\0\x03{\x01\x22\x08messagesA\x01o\x22\x06future".as_slice(), suffix, b"{\x01$\0\x01{\x02"].concat();
            let row = read(&body, 100).unwrap();
            assert_eq!(
                row["future"],
                serde_json::json!({"nested":[false,null,"猫"]})
            );
            assert_eq!(row["messages"][0]["future"], row["future"]);
            assert!(read(&body, 10).is_err());
        }
    }

    #[test]
    fn rejects_cycles_forward_references_holes_and_duplicate_indices() {
        for body in [
            b"A\x01^\0$\0\x01".as_slice(),
            b"^\x01",
            b"a\x02I\x020@\x01\x02",
            b"a\x02I\0FI\0T@\x02\x02",
        ] {
            assert!(read(body, 100).is_err());
        }
    }
}
