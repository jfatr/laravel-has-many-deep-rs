//! The rows of an eager load: the related model, the keys that match it to its far parents, and
//! the intermediate columns it was asked to carry.

use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;
use std::hash::Hash;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use laravel::db::{Decode, FromRow, Row, Value};
use laravel::model::Model;
use laravel::numeric::Decimal;
use laravel::str::Ulid;
use laravel::time::Timestamp;
use laravel::time::civil::{Date, DateTime, Time};
use serde::de::DeserializeOwned;

/// The alias of the first column of the far parent's key in an eager load, as the PHP package's.
pub(crate) const THROUGH_KEY: &str = "laravel_through_key";
/// The prefix of the aliases of `with_pivot` columns: `laravel_pivot_{table}_{column}`, by index.
pub(crate) const PIVOT: &str = "laravel_pivot_";
/// The prefix of the aliases of `with_intermediate` keys: `laravel_intermediate_{index}`.
pub(crate) const INTERMEDIATE: &str = "laravel_intermediate_";

/// The alias of column `index` of the far parent's key, `laravel_through_key_1` for the second.
pub(crate) fn through_alias(index: usize) -> String {
    if index == 0 {
        THROUGH_KEY.to_owned()
    } else {
        format!("{THROUGH_KEY}_{index}")
    }
}

/// A key value that a row and a model compare equal by, whatever the column's exact type:
/// integers as `i64`, a ULID as its lowercase text, everything else as its text.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum MatchKey {
    Integer(i64),
    Text(String),
    /// A laravel-rust `Ulid`, in lowercase as laravel-rust writes it. A ULID matches whatever its
    /// case, as laravel-rust's own relations match it, and never a string key of the same text.
    Ulid(String),
}

impl MatchKey {
    /// This key, read from a row, typed after a model's ULID key it is matched against: text that
    /// is a ULID in any case, such as the uppercase keys laravel-rust 0.3 stored and MySQL still
    /// finds, becomes [`MatchKey::Ulid`]. Anything else stays as it is.
    pub(crate) fn into_ulid(self) -> Self {
        match self {
            Self::Text(text) => match text.parse::<Ulid>() {
                Ok(ulid) => Self::Ulid(ulid.to_string()),
                Err(_) => Self::Text(text),
            },
            other => other,
        }
    }
}

impl Decode for MatchKey {
    fn decode(row: &Row, index: usize) -> laravel::Result<Self> {
        // An unsigned key above `i64::MAX` reads as its decimal text, as `match_key` gives it.
        // A row doesn't say whether text is a ULID: `into_ulid` types it after the model key.
        i64::decode(row, index)
            .map(Self::Integer)
            .or_else(|_| u64::decode(row, index).map(|value| Self::Text(value.to_string())))
            .or_else(|_| String::decode(row, index).map(Self::Text))
    }
}

/// `value` as a [`MatchKey`], or `None` when it's `NULL`, which matches nothing.
pub(crate) fn match_key(value: &Value<'_>) -> Option<MatchKey> {
    Some(match value {
        Value::SmallInteger(value) => MatchKey::Integer((*value)?.into()),
        Value::Integer(value) => MatchKey::Integer((*value)?.into()),
        Value::BigInteger(value) => MatchKey::Integer((*value)?),
        Value::UnsignedInteger(value) => {
            let value = (*value)?;
            i64::try_from(value)
                .map_or_else(|_| MatchKey::Text(value.to_string()), MatchKey::Integer)
        }
        Value::Text(value) => MatchKey::Text(value.as_deref()?.to_owned()),
        Value::Uuid(value) => MatchKey::Text((*value)?.to_string()),
        Value::Ulid(value) => MatchKey::Ulid((*value)?.to_string()),
        other => {
            // Not one of laravel-rust's key types: compare by its debug text, which a NULL of any
            // type spells with `None`.
            let text = format!("{other:?}");
            if text.ends_with("(None)") {
                return None;
            }
            MatchKey::Text(text)
        }
    })
}

/// The value of `M`'s column `column` (qualified or not) in `model`.
pub(crate) fn column_value<M: Model>(model: &M, column: &str) -> laravel::Result<Value<'static>> {
    let name = column.rsplit('.').next().unwrap_or(column);
    M::META
        .columns
        .iter()
        .find(|field| field.name == name)
        .map(|field| (field.value)(model).into_owned())
        .ok_or_else(|| {
            laravel::Error::msg(format!(
                "the model `{}` has no column `{name}`",
                M::META.name
            ))
        })
}

/// One column of a pivot row, read as the first of an integer, a float, text, a decimal, a
/// boolean, a timestamp, a date and time, a date, a time, JSON or bytes that it decodes as.
struct PivotValue(serde_json::Value);

impl PivotValue {
    /// A value read as its text, `NULL` as `null`.
    fn text(value: Option<impl fmt::Display>) -> Self {
        Self(value.map_or(serde_json::Value::Null, |value| value.to_string().into()))
    }
}

impl Decode for PivotValue {
    const NULLABLE: bool = true;

    fn decode(row: &Row, index: usize) -> laravel::Result<Self> {
        if let Ok(value) = Option::<i64>::decode(row, index) {
            return Ok(Self(value.map_or(serde_json::Value::Null, Into::into)));
        }
        if let Ok(value) = Option::<f64>::decode(row, index) {
            return Ok(Self(value.map_or(serde_json::Value::Null, Into::into)));
        }
        if let Ok(value) = Option::<String>::decode(row, index) {
            return Ok(Self(value.map_or(serde_json::Value::Null, Into::into)));
        }
        // After `String`, so that it only reads the decimal columns text can't, and never
        // rewrites a text column that looks like a number.
        if let Ok(value) = Option::<Decimal>::decode(row, index) {
            return Ok(Self::text(value));
        }
        if let Ok(value) = Option::<bool>::decode(row, index) {
            return Ok(Self(value.map_or(serde_json::Value::Null, Into::into)));
        }
        if let Ok(value) = Option::<Timestamp>::decode(row, index) {
            return Ok(Self::text(value));
        }
        if let Ok(value) = Option::<DateTime>::decode(row, index) {
            return Ok(Self::text(value));
        }
        if let Ok(value) = Option::<Date>::decode(row, index) {
            return Ok(Self::text(value));
        }
        if let Ok(value) = Option::<Time>::decode(row, index) {
            return Ok(Self::text(value));
        }
        if let Ok(value) = Option::<serde_json::Value>::decode(row, index) {
            return Ok(Self(value.unwrap_or(serde_json::Value::Null)));
        }
        Option::<Vec<u8>>::decode(row, index)
            .map(|value| Self(value.map_or(serde_json::Value::Null, Into::into)))
    }
}

/// A row of an eager load, before its keys and intermediate columns are matched.
pub(crate) struct DeepRow<R> {
    pub(crate) model: R,
    /// The far parent's key, a value per column of a composite key.
    pub(crate) through: Vec<Option<MatchKey>>,
    /// The `with_pivot` columns by alias.
    pub(crate) pivots: Vec<(String, serde_json::Value)>,
    /// The `with_intermediate` keys by alias.
    pub(crate) intermediates: Vec<(String, Option<MatchKey>)>,
}

impl<R: Model> FromRow for DeepRow<R> {
    fn from_row(row: &Row) -> laravel::Result<Self> {
        let model = R::from_row(row)?;
        let mut through = Vec::new();
        let mut pivots = Vec::new();
        let mut intermediates = Vec::new();
        for name in row.column_names() {
            if name.starts_with(THROUGH_KEY) {
                through.push(row.try_get::<Option<MatchKey>>(name)?);
            } else if name.starts_with(PIVOT) {
                pivots.push((name.to_owned(), row.try_get::<PivotValue>(name)?.0));
            } else if name.starts_with(INTERMEDIATE) {
                intermediates.push((name.to_owned(), row.try_get::<Option<MatchKey>>(name)?));
            }
        }
        Ok(Self {
            model,
            through,
            pivots,
            intermediates,
        })
    }
}

/// The columns of an intermediate table that [`with_pivot`](crate::HasManyDeep::with_pivot) reads
/// with each related model, as the PHP package's `Pivot`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pivot {
    columns: BTreeMap<String, serde_json::Value>,
}

impl Pivot {
    pub(crate) fn insert(&mut self, column: String, value: serde_json::Value) {
        self.columns.insert(column, value);
    }

    /// The value of `column`, deserialized as `T`.
    ///
    /// Columns are read as the first of an integer, a float, text, a decimal (as its text), a
    /// boolean, a timestamp, a date and time, a date or a time (each as its ISO 8601 text), JSON
    /// or bytes that they decode as, so a SQLite boolean reads as `0` or `1` and a date as its
    /// text on every database.
    ///
    /// # Errors
    ///
    /// Returns an error when the pivot has no such column or its value doesn't deserialize as `T`.
    pub fn get<T: DeserializeOwned>(&self, column: &str) -> laravel::Result<T> {
        let value = self
            .columns
            .get(column)
            .ok_or_else(|| laravel::Error::msg(format!("the pivot has no column `{column}`")))?;
        Ok(serde_json::from_value(value.clone())?)
    }

    /// All the columns, deserialized as one `T`, such as a struct with a field for each column.
    ///
    /// # Errors
    ///
    /// Returns an error when the columns don't deserialize as `T`.
    pub fn deserialize<T: DeserializeOwned>(&self) -> laravel::Result<T> {
        let object = self
            .columns
            .clone()
            .into_iter()
            .collect::<serde_json::Map<_, _>>();
        Ok(serde_json::from_value(serde_json::Value::Object(object))?)
    }

    /// The columns by name, as JSON values.
    #[must_use]
    pub fn columns(&self) -> &BTreeMap<String, serde_json::Value> {
        &self.columns
    }
}

/// A related model with the intermediate models and pivot rows it was reached through, as the
/// PHP package's `withIntermediate` and `withPivot` set them as relations of the model.
///
/// It derefs to the model.
pub struct Deep<R> {
    pub(crate) model: R,
    pub(crate) pivots: BTreeMap<String, Pivot>,
    pub(crate) intermediates: BTreeMap<String, Arc<dyn Any + Send + Sync>>,
}

impl<R> Deep<R> {
    /// The related model.
    pub fn into_model(self) -> R {
        self.model
    }

    /// The model itself.
    pub fn model(&self) -> &R {
        &self.model
    }

    /// The pivot row read under `accessor` (the table's name unless `with_pivot_as` named another).
    #[must_use]
    pub fn pivot(&self, accessor: &str) -> Option<&Pivot> {
        self.pivots.get(accessor)
    }

    /// The intermediate model `I` read under `accessor` (the model's snake case name unless
    /// `with_intermediate_as` named another), or `None` when the row's intermediate key is `NULL`
    /// or names no row.
    #[must_use]
    pub fn intermediate<I: Model>(&self, accessor: &str) -> Option<&I> {
        self.intermediates.get(accessor)?.downcast_ref::<I>()
    }
}

impl<R> Deref for Deep<R> {
    type Target = R;

    fn deref(&self) -> &R {
        &self.model
    }
}

impl<R> DerefMut for Deep<R> {
    fn deref_mut(&mut self) -> &mut R {
        &mut self.model
    }
}

impl<R: Clone> Clone for Deep<R> {
    fn clone(&self) -> Self {
        Self {
            model: self.model.clone(),
            pivots: self.pivots.clone(),
            intermediates: self.intermediates.clone(),
        }
    }
}

impl<R: fmt::Debug> fmt::Debug for Deep<R> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Deep")
            .field("model", &self.model)
            .field("pivots", &self.pivots)
            .field(
                "intermediates",
                &self.intermediates.keys().collect::<Vec<_>>(),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_match_across_integer_widths() {
        assert_eq!(
            match_key(&Value::Integer(Some(5))),
            Some(MatchKey::Integer(5))
        );
        assert_eq!(
            match_key(&Value::BigInteger(Some(5))),
            Some(MatchKey::Integer(5))
        );
        assert_eq!(match_key(&Value::BigInteger(None)), None);
        assert_eq!(match_key(&Value::Text(None)), None);
        assert_eq!(
            match_key(&Value::Text(Some("a".into()))),
            Some(MatchKey::Text("a".into()))
        );
    }

    #[test]
    fn ulids_match_whatever_their_case_and_only_ulids() {
        let ulid: Ulid = "01JFK3Z8N4C5V6B7M8Q9R0S1T2".parse().unwrap();
        let lowercase = "01jfk3z8n4c5v6b7m8q9r0s1t2";
        assert_eq!(
            match_key(&Value::Ulid(Some(ulid))),
            Some(MatchKey::Ulid(lowercase.into()))
        );
        assert_ne!(
            match_key(&Value::Ulid(Some(ulid))),
            match_key(&Value::Text(Some(lowercase.into())))
        );
        assert_eq!(
            MatchKey::Text("01JFK3Z8N4C5V6B7M8Q9R0S1T2".into()).into_ulid(),
            MatchKey::Ulid(lowercase.into())
        );
        assert_eq!(
            MatchKey::Text("ABC".into()).into_ulid(),
            MatchKey::Text("ABC".into())
        );
        assert_eq!(MatchKey::Integer(5).into_ulid(), MatchKey::Integer(5));
    }

    #[test]
    fn through_aliases() {
        assert_eq!(through_alias(0), "laravel_through_key");
        assert_eq!(through_alias(2), "laravel_through_key_2");
    }
}
