//! Reading JSON with the path of every field kept, so that every refusal names where it
//! is, and every field the schema does not know is reported (never silently ignored).

use std::cell::RefCell;
use std::collections::BTreeSet;

use serde_json::{Map, Value};

use crate::error::{ProfileError, ProfileErrorKind as K, ProfileResult};

/// The warnings collected while a document is read.
#[derive(Debug, Default)]
pub(crate) struct Warnings(RefCell<Vec<String>>);

impl Warnings {
    pub(crate) fn push(&self, warning: String) {
        self.0.borrow_mut().push(warning);
    }

    pub(crate) fn take(self) -> Vec<String> {
        self.0.into_inner()
    }
}

/// The JSON kind of a value, for messages.
pub(crate) fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "true or false",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// Joins a path and a key.
pub(crate) fn join(path: &str, key: &str) -> String {
    if path.is_empty() { key.to_string() } else { format!("{path}.{key}") }
}

/// An object being read: its fields, its path, the fields read so far.
pub(crate) struct Obj<'a> {
    map: &'a Map<String, Value>,
    path: String,
    read: RefCell<BTreeSet<&'a str>>,
    warnings: &'a Warnings,
}

impl<'a> Obj<'a> {
    /// `value` as an object at `path`.
    pub(crate) fn new(value: &'a Value, path: &str, warnings: &'a Warnings) -> ProfileResult<Self> {
        match value {
            Value::Object(map) => Ok(Self { map, path: path.to_string(), read: RefCell::new(BTreeSet::new()), warnings }),
            other => Err(ProfileError::new(path, K::WrongType, format!("expected an object, found {}", kind_of(other)))),
        }
    }

    /// The path of this object.
    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    /// The path of one of its fields.
    pub(crate) fn at(&self, key: &str) -> String {
        join(&self.path, key)
    }

    /// The warnings of the document.
    pub(crate) fn warnings(&self) -> &'a Warnings {
        self.warnings
    }

    /// The raw value of a field, if present (marks it as read).
    pub(crate) fn opt(&self, key: &str) -> Option<&'a Value> {
        let (k, v) = self.map.get_key_value(key)?;
        self.read.borrow_mut().insert(k.as_str());
        Some(v)
    }

    /// The raw value of a required field.
    pub(crate) fn req(&self, key: &str) -> ProfileResult<&'a Value> {
        self.opt(key).ok_or_else(|| ProfileError::new(&self.at(key), K::Missing, "required field is missing"))
    }

    /// A required nested object.
    pub(crate) fn obj(&self, key: &str) -> ProfileResult<Obj<'a>> {
        Obj::new(self.req(key)?, &self.at(key), self.warnings)
    }

    /// An optional nested object.
    pub(crate) fn opt_obj(&self, key: &str) -> ProfileResult<Option<Obj<'a>>> {
        self.opt(key).map(|v| Obj::new(v, &self.at(key), self.warnings)).transpose()
    }

    /// A required string (an empty or blank one is refused).
    pub(crate) fn string(&self, key: &str) -> ProfileResult<String> {
        string_at(self.req(key)?, &self.at(key))
    }

    /// An optional string.
    pub(crate) fn opt_string(&self, key: &str) -> ProfileResult<Option<String>> {
        self.opt(key).map(|v| string_at(v, &self.at(key))).transpose()
    }

    /// An optional true/false, `default` when absent.
    pub(crate) fn bool_or(&self, key: &str, default: bool) -> ProfileResult<bool> {
        self.opt(key).map_or(Ok(default), |v| bool_at(v, &self.at(key)))
    }

    /// A required whole number in `lo..=hi`.
    pub(crate) fn whole(&self, key: &str, lo: i64, hi: i64) -> ProfileResult<i64> {
        whole_at(self.req(key)?, &self.at(key), lo, hi)
    }

    /// An optional whole number in `lo..=hi`.
    pub(crate) fn opt_whole(&self, key: &str, lo: i64, hi: i64) -> ProfileResult<Option<i64>> {
        self.opt(key).map(|v| whole_at(v, &self.at(key), lo, hi)).transpose()
    }

    /// A required number in `lo..=hi`.
    pub(crate) fn number(&self, key: &str, lo: f64, hi: f64) -> ProfileResult<f64> {
        number_at(self.req(key)?, &self.at(key), lo, hi)
    }

    /// An optional number in `lo..=hi`.
    pub(crate) fn opt_number(&self, key: &str, lo: f64, hi: f64) -> ProfileResult<Option<f64>> {
        self.opt(key).map(|v| number_at(v, &self.at(key), lo, hi)).transpose()
    }

    /// A required name from a closed vocabulary; `kind` is the error class of a name
    /// outside it ([`K::UnknownProcedure`] for procedure names).
    pub(crate) fn name<T: Copy>(&self, key: &str, vocabulary: &[(&str, T)], kind: K) -> ProfileResult<T> {
        name_at(self.req(key)?, &self.at(key), vocabulary, kind)
    }

    /// Reports every field that was never read as unknown.
    pub(crate) fn done(self) {
        let read = self.read.borrow();
        for key in self.map.keys() {
            if !read.contains(key.as_str()) {
                self.warnings.push(format!(
                    "unknown field \"{}\" ignored (not in schema version {})",
                    self.at(key),
                    crate::SCHEMA_VERSION
                ));
            }
        }
    }
}

pub(crate) fn string_at(v: &Value, path: &str) -> ProfileResult<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Ok(s.clone()),
        Value::String(_) => Err(ProfileError::new(path, K::Invalid, "must not be empty")),
        other => Err(ProfileError::new(path, K::WrongType, format!("expected a string, found {}", kind_of(other)))),
    }
}

pub(crate) fn bool_at(v: &Value, path: &str) -> ProfileResult<bool> {
    v.as_bool().ok_or_else(|| ProfileError::new(path, K::WrongType, format!("expected true or false, found {}", kind_of(v))))
}

pub(crate) fn number_at(v: &Value, path: &str, lo: f64, hi: f64) -> ProfileResult<f64> {
    let x = v
        .as_f64()
        .filter(|x| x.is_finite())
        .ok_or_else(|| ProfileError::new(path, K::WrongType, format!("expected a number, found {}", kind_of(v))))?;
    if !(lo..=hi).contains(&x) {
        return Err(ProfileError::new(path, K::OutOfRange, format!("{x} is outside {lo} to {hi}")));
    }
    Ok(x)
}

pub(crate) fn whole_at(v: &Value, path: &str, lo: i64, hi: i64) -> ProfileResult<i64> {
    let whole = v.as_i64().or_else(|| v.as_f64().filter(|x| x.fract() == 0.0 && x.abs() < 9.0e15).map(|x| x as i64));
    let x = match (whole, v) {
        (Some(x), _) => x,
        (None, Value::Number(_)) => {
            return Err(ProfileError::new(path, K::WrongType, format!("expected a whole number, found {v}")));
        }
        (None, other) => {
            return Err(ProfileError::new(path, K::WrongType, format!("expected a whole number, found {}", kind_of(other))));
        }
    };
    if !(lo..=hi).contains(&x) {
        return Err(ProfileError::new(path, K::OutOfRange, format!("{x} is outside {lo} to {hi}")));
    }
    Ok(x)
}

pub(crate) fn list_at<'a>(v: &'a Value, path: &str) -> ProfileResult<&'a [Value]> {
    v.as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| ProfileError::new(path, K::WrongType, format!("expected a list, found {}", kind_of(v))))
}

pub(crate) fn name_at<T: Copy>(v: &Value, path: &str, vocabulary: &[(&str, T)], kind: K) -> ProfileResult<T> {
    let name = v
        .as_str()
        .ok_or_else(|| ProfileError::new(path, K::WrongType, format!("expected a string, found {}", kind_of(v))))?;
    vocabulary.iter().find(|(n, _)| *n == name).map(|(_, t)| *t).ok_or_else(|| {
        let known: Vec<String> = vocabulary.iter().map(|(n, _)| format!("\"{n}\"")).collect();
        let what = if kind == K::UnknownProcedure { "procedure" } else { "value" };
        ProfileError::new(path, kind, format!("unknown {what} \"{name}\" (this library knows {})", known.join(", ")))
    })
}

/// A list of exactly `N` numbers in `lo..=hi`.
pub(crate) fn numbers_at<const N: usize>(v: &Value, path: &str, lo: f64, hi: f64) -> ProfileResult<[f64; N]> {
    let list = list_at(v, path)?;
    if list.len() != N {
        return Err(ProfileError::new(path, K::OutOfRange, format!("expected {N} numbers, found {}", list.len())));
    }
    let mut out = [0.0; N];
    for (i, (o, x)) in out.iter_mut().zip(list).enumerate() {
        *o = number_at(x, &format!("{path}[{i}]"), lo, hi)?;
    }
    Ok(out)
}

/// A USB or Bluetooth identifier: exactly four hexadecimal digits.
pub(crate) fn hex16_at(v: &Value, path: &str) -> ProfileResult<u16> {
    let s = v
        .as_str()
        .ok_or_else(|| ProfileError::new(path, K::WrongType, format!("expected four hexadecimal digits as a string, found {}", kind_of(v))))?;
    if s.len() != 4 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ProfileError::new(path, K::Invalid, format!("\"{s}\" is not four hexadecimal digits (for example \"045e\")")));
    }
    u16::from_str_radix(s, 16).map_err(|_| ProfileError::new(path, K::Invalid, format!("\"{s}\" is not a hexadecimal number")))
}

/// Bytes written as two-digit hexadecimal numbers separated by spaces (`"12 01"`).
pub(crate) fn hex_bytes_at(v: &Value, path: &str) -> ProfileResult<Vec<u8>> {
    let s = v
        .as_str()
        .ok_or_else(|| ProfileError::new(path, K::WrongType, format!("expected bytes as a string such as \"12 01\", found {}", kind_of(v))))?;
    let bytes = s
        .split_ascii_whitespace()
        .map(|b| (b.len() == 2).then(|| u8::from_str_radix(b, 16).ok()).flatten())
        .collect::<Option<Vec<u8>>>()
        .ok_or_else(|| ProfileError::new(path, K::Invalid, format!("\"{s}\" is not two-digit hexadecimal bytes separated by spaces")))?;
    if bytes.is_empty() || bytes.len() > 64 {
        return Err(ProfileError::new(path, K::OutOfRange, format!("{} bytes; 1 to 64 are allowed", bytes.len())));
    }
    Ok(bytes)
}
