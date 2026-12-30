//! Narrow Web Crypto surface for the database drivers. All primitives use
//! the host's existing provider. No exports, key handles or raw secrets in logs.
use super::*;
use aws_lc_rs::{
    digest, hmac, pbkdf2, rand,
    rsa::{
        OAEP_SHA1_MGF1SHA1, OAEP_SHA256_MGF1SHA256, OAEP_SHA384_MGF1SHA384, OAEP_SHA512_MGF1SHA512,
        OaepAlgorithm, OaepPublicEncryptingKey, PublicEncryptingKey,
    },
};
use rquickjs::{
    ArrayBuffer, Class, IntoJs, JsLifetime, Promise, TypedArray,
    class::{JsClass, Readable, Trace, Tracer},
    function::Constructor,
};
use std::num::NonZeroU32;
use zeroize::Zeroizing;

enum KeyMaterial {
    Symmetric(Zeroizing<Vec<u8>>),
    RsaPublic(PublicEncryptingKey),
}

struct Key {
    material: KeyMaterial,
    charged_bytes: usize,
    algorithm: String,
    hash: String,
    usages: Vec<String>,
    used: Rc<Cell<usize>>,
}
impl Drop for Key {
    fn drop(&mut self) {
        self.used
            .set(self.used.get().saturating_sub(self.charged_bytes));
    }
}
// SAFETY: Key contains no JS references and is independent of the JS lifetime.
unsafe impl<'js> JsLifetime<'js> for Key {
    type Changed<'to> = Key;
}
impl<'js> Trace<'js> for Key {
    fn trace<'a>(&self, _: Tracer<'a, 'js>) {}
}
impl<'js> JsClass<'js> for Key {
    const NAME: &'static str = "CryptoKey";
    type Mutable = Readable;
    fn constructor(_: &Ctx<'js>) -> Result<Option<Constructor<'js>>> {
        Ok(None)
    }
}
fn name(v: Value) -> Result<String> {
    if let Some(s) = v.as_string() {
        return s.to_string().map(|s| s.to_ascii_uppercase());
    }
    v.as_object()
        .ok_or(Error::Unknown)?
        .get::<_, String>("name")
        .map(|s| s.to_ascii_uppercase())
}
fn hash(v: &Value) -> Result<String> {
    name(v.as_object().ok_or(Error::Unknown)?.get("hash")?)
}

fn bytes(value: &Value) -> Result<Vec<u8>> {
    let obj = value.as_object().ok_or(Error::Unknown)?;
    // SAFETY: the view is copied before invoking any JS or detaching buffers.
    let slice = unsafe {
        if let Some(buffer) = super::codecs::buffer(obj) {
            buffer.as_bytes().map(|b| b.to_vec())
        } else if let Some(array) = obj.as_typed_array::<u8>() {
            array.as_bytes().map(|b| b.to_vec())
        } else if let (Ok(buf), Ok(offset), Ok(len)) = (
            obj.get::<_, ArrayBuffer>("buffer"),
            obj.get::<_, usize>("byteOffset"),
            obj.get::<_, usize>("byteLength"),
        ) {
            buf.as_bytes()
                .and_then(|b| b.get(offset..offset.checked_add(len)?))
                .map(|b| b.to_vec())
        } else {
            None
        }
    }
    .ok_or(Error::Unknown)?;
    if slice.len() > 8 << 20 {
        return Err(Error::Unknown);
    }
    Ok(slice)
}

fn settle<'js, T: IntoJs<'js>>(
    cx: &Ctx<'js>,
    operation: impl FnOnce() -> Result<T>,
) -> Result<Promise<'js>> {
    let (p, ok, fail) = cx.promise()?;
    match operation() {
        Ok(value) => ok.call::<_, ()>((value,))?,
        Err(error) => {
            if error.is_exception() {
                let _ = cx.catch();
            }
            fail.call::<_, ()>(("Unsupported or invalid crypto operation",))?;
        }
    }
    Ok(p)
}
fn hmac_algorithm(hash: &str) -> Result<hmac::Algorithm> {
    Ok(match hash {
        "SHA-1" => hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
        "SHA-256" => hmac::HMAC_SHA256,
        "SHA-384" => hmac::HMAC_SHA384,
        "SHA-512" => hmac::HMAC_SHA512,
        _ => return Err(Error::Unknown),
    })
}

fn oaep_algorithm(hash: &str) -> Result<&'static OaepAlgorithm> {
    Ok(match hash {
        "SHA-1" => &OAEP_SHA1_MGF1SHA1,
        "SHA-256" => &OAEP_SHA256_MGF1SHA256,
        "SHA-384" => &OAEP_SHA384_MGF1SHA384,
        "SHA-512" => &OAEP_SHA512_MGF1SHA512,
        _ => return Err(Error::Unknown),
    })
}

fn import<'js>(
    cx: &Ctx<'js>,
    used: Rc<Cell<usize>>,
    data: Zeroizing<Vec<u8>>,
    algo: Value<'js>,
    extractable: bool,
    usages: Vec<String>,
) -> Result<Class<'js, Key>> {
    let algorithm = name(algo.clone())?;
    let allowed: &[&str] = match algorithm.as_str() {
        "HMAC" => &["sign", "verify"],
        "PBKDF2" => &["deriveBits", "deriveKey"],
        _ => return Err(Error::Unknown),
    };
    if extractable
        || usages.is_empty()
        || !usages.iter().all(|u| allowed.contains(&u.as_str()))
        || data.len() > 65536
        || data.len() + used.get() > 1 << 20
    {
        return Err(Error::Unknown);
    }
    let hash = if algorithm == "HMAC" {
        if data.is_empty() {
            return Err(Error::Unknown);
        }
        let h = hash(&algo)?;
        hmac_algorithm(&h)?;
        h
    } else {
        String::new()
    };
    let charged_bytes = data.len();
    used.set(used.get() + charged_bytes);
    Class::instance(
        cx.clone(),
        Key {
            material: KeyMaterial::Symmetric(data),
            charged_bytes,
            algorithm,
            hash,
            usages,
            used,
        },
    )
}

fn import_spki<'js>(
    cx: &Ctx<'js>,
    used: Rc<Cell<usize>>,
    der: Vec<u8>,
    algo: Value<'js>,
    extractable: bool,
    usages: Vec<String>,
) -> Result<Class<'js, Key>> {
    let algorithm = name(algo.clone())?;
    if algorithm != "RSA-OAEP"
        || extractable
        || usages.is_empty()
        || !usages.iter().all(|u| u == "encrypt")
        || der.is_empty()
        || der.len() > 16384
        || der.len() + used.get() > 1 << 20
    {
        return Err(Error::Unknown);
    }
    let h = hash(&algo)?;
    oaep_algorithm(&h)?;
    let public_key = PublicEncryptingKey::from_der(&der).map_err(|_| Error::Unknown)?;
    let charged_bytes = der.len();
    used.set(used.get() + charged_bytes);
    Class::instance(
        cx.clone(),
        Key {
            material: KeyMaterial::RsaPublic(public_key),
            charged_bytes,
            algorithm,
            hash: h,
            usages,
            used,
        },
    )
}

fn derive(params: Object, key: &Key, usage: &str, bits: u32) -> Result<Zeroizing<Vec<u8>>> {
    let KeyMaterial::Symmetric(secret) = &key.material else {
        return Err(Error::Unknown);
    };
    if key.algorithm != "PBKDF2"
        || !key.usages.iter().any(|x| x == usage)
        || name(params.clone().into_value())? != "PBKDF2"
        || bits == 0
        || bits % 8 != 0
        || bits > 1024
    {
        return Err(Error::Unknown);
    }
    let salt = bytes(&params.get("salt")?)?;
    let rounds = NonZeroU32::new(params.get::<_, u32>("iterations")?).ok_or(Error::Unknown)?;
    if rounds.get() > 1_000_000 || salt.len() > 65536 {
        return Err(Error::Unknown);
    }
    let alg = match name(params.get("hash")?)?.as_str() {
        "SHA-1" => pbkdf2::PBKDF2_HMAC_SHA1,
        "SHA-256" => pbkdf2::PBKDF2_HMAC_SHA256,
        "SHA-384" => pbkdf2::PBKDF2_HMAC_SHA384,
        "SHA-512" => pbkdf2::PBKDF2_HMAC_SHA512,
        _ => return Err(Error::Unknown),
    };
    let mut output = Zeroizing::new(vec![0; bits as usize / 8]);
    pbkdf2::derive(alg, rounds, &salt, secret, &mut output);
    Ok(output)
}

pub(super) fn install<'js>(ctx: &Ctx<'js>) -> Result<()> {
    let crypto = Object::new(ctx.clone())?;
    crypto.set(
        "getRandomValues",
        Function::new(ctx.clone(), |array: TypedArray<'js, u8>| {
            if array.len() > 65536 {
                return Err(Error::Unknown);
            }
            let mut buf = vec![0; array.len()];
            rand::fill(&mut buf).map_err(|_| Error::Unknown)?;
            for (index, byte) in buf.into_iter().enumerate() {
                array.as_object().set(index as u32, byte)?;
            }
            Ok(array)
        })?,
    )?;
    crypto.set(
        "randomUUID",
        Function::new(ctx.clone(), || uuid::Uuid::new_v4().to_string())?,
    )?;
    let subtle = Object::new(ctx.clone())?;
    subtle.set(
        "digest",
        Function::new(
            ctx.clone(),
            |cx: Ctx<'js>, algo: Value<'js>, data: Value<'js>| {
                settle(&cx, || {
                    let alg = match name(algo)?.as_str() {
                        "SHA-1" => &digest::SHA1_FOR_LEGACY_USE_ONLY,
                        "SHA-256" => &digest::SHA256,
                        "SHA-384" => &digest::SHA384,
                        "SHA-512" => &digest::SHA512,
                        _ => return Err(Error::Unknown),
                    };
                    ArrayBuffer::new_copy::<u8>(
                        cx.clone(),
                        digest::digest(alg, &bytes(&data)?).as_ref(),
                    )
                })
            },
        )?,
    )?;
    let used = Rc::new(Cell::new(0));
    let imports = used.clone();
    subtle.set(
        "importKey",
        Function::new(
            ctx.clone(),
            move |cx: Ctx<'js>,
                  format: String,
                  data: Value<'js>,
                  algo: Value<'js>,
                  extractable: bool,
                  usages: Vec<String>| {
                settle(&cx, || match format.as_str() {
                    "raw" => import(
                        &cx,
                        imports.clone(),
                        Zeroizing::new(bytes(&data)?),
                        algo,
                        extractable,
                        usages,
                    ),
                    "spki" => import_spki(
                        &cx,
                        imports.clone(),
                        bytes(&data)?,
                        algo,
                        extractable,
                        usages,
                    ),
                    _ => Err(Error::Unknown),
                })
            },
        )?,
    )?;
    subtle.set(
        "sign",
        Function::new(
            ctx.clone(),
            |cx: Ctx<'js>, algo: Value<'js>, key: Class<'js, Key>, data: Value<'js>| {
                settle(&cx, || {
                    let key = key.try_borrow()?;
                    let KeyMaterial::Symmetric(secret) = &key.material else {
                        return Err(Error::Unknown);
                    };
                    if name(algo)? != "HMAC" || !key.usages.iter().any(|u| u == "sign") {
                        return Err(Error::Unknown);
                    }
                    let k = hmac::Key::new(hmac_algorithm(&key.hash)?, secret);
                    ArrayBuffer::new_copy::<u8>(cx.clone(), hmac::sign(&k, &bytes(&data)?).as_ref())
                })
            },
        )?,
    )?;
    subtle.set(
        "verify",
        Function::new(
            ctx.clone(),
            |cx: Ctx<'js>,
             algo: Value<'js>,
             key: Class<'js, Key>,
             signature: Value<'js>,
             data: Value<'js>| {
                settle(&cx, || {
                    let key = key.try_borrow()?;
                    let KeyMaterial::Symmetric(secret) = &key.material else {
                        return Err(Error::Unknown);
                    };
                    if name(algo)? != "HMAC" || !key.usages.iter().any(|u| u == "verify") {
                        return Err(Error::Unknown);
                    }
                    let k = hmac::Key::new(hmac_algorithm(&key.hash)?, secret);
                    Ok(hmac::verify(&k, &bytes(&data)?, &bytes(&signature)?).is_ok())
                })
            },
        )?,
    )?;
    subtle.set(
        "deriveBits",
        Function::new(
            ctx.clone(),
            |cx: Ctx<'js>, params: Object<'js>, key: Class<'js, Key>, bits: u32| {
                settle(&cx, || {
                    let output = derive(params, &*key.try_borrow()?, "deriveBits", bits)?;
                    ArrayBuffer::new_copy::<u8>(cx.clone(), output.as_slice())
                })
            },
        )?,
    )?;
    subtle.set(
        "deriveKey",
        Function::new(
            ctx.clone(),
            move |cx: Ctx<'js>,
                  params: Object<'js>,
                  key: Class<'js, Key>,
                  algo: Value<'js>,
                  extractable: bool,
                  usages: Vec<String>| {
                settle(&cx, || {
                    if name(algo.clone())? != "HMAC" {
                        return Err(Error::Unknown);
                    }
                    let bits = algo
                        .as_object()
                        .ok_or(Error::Unknown)?
                        .get::<_, Option<u32>>("length")?
                        .unwrap_or(match hash(&algo)?.as_str() {
                            "SHA-384" | "SHA-512" => 1024,
                            _ => 512,
                        });
                    let data = derive(params, &*key.try_borrow()?, "deriveKey", bits)?;
                    import(&cx, used.clone(), data, algo, extractable, usages)
                })
            },
        )?,
    )?;
    subtle.set(
        "encrypt",
        Function::new(
            ctx.clone(),
            |cx: Ctx<'js>, algo: Value<'js>, key: Class<'js, Key>, data: Value<'js>| {
                settle(&cx, || {
                    let key = key.try_borrow()?;
                    let KeyMaterial::RsaPublic(public_key) = &key.material else {
                        return Err(Error::Unknown);
                    };
                    if name(algo.clone())? != "RSA-OAEP"
                        || key.algorithm != "RSA-OAEP"
                        || !key.usages.iter().any(|u| u == "encrypt")
                    {
                        return Err(Error::Unknown);
                    }
                    let label = algo
                        .as_object()
                        .and_then(|o| o.get::<_, Option<Value>>("label").ok().flatten())
                        .filter(|v| !v.is_undefined() && !v.is_null())
                        .map(|v| bytes(&v))
                        .transpose()?;
                    let plaintext = bytes(&data)?;
                    let oaep =
                        OaepPublicEncryptingKey::new(public_key.clone()).map_err(|_| Error::Unknown)?;
                    let alg = oaep_algorithm(&key.hash)?;
                    let mut out = vec![0u8; oaep.ciphertext_size()];
                    let encrypted = oaep
                        .encrypt(alg, &plaintext, &mut out, label.as_deref())
                        .map_err(|_| Error::Unknown)?;
                    ArrayBuffer::new_copy::<u8>(cx.clone(), encrypted)
                })
            },
        )?,
    )?;
    crypto.set("subtle", subtle)?;
    ctx.globals().set("crypto", crypto)
}
