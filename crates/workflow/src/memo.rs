use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

use temporalio_common_wasm::{
    data_converters::{
        GenericPayloadConverter, PayloadConversionError, PayloadConverter, SerializationContext,
        SerializationContextData, TemporalDeserializable, TemporalSerializable,
    },
    protos::temporal::api::common::v1::{Memo as ProtoMemo, Payload},
};

trait SerializableMemoValue {
    fn to_payload(
        &self,
        payload_converter: &PayloadConverter,
    ) -> Result<Payload, PayloadConversionError>;
}

impl<T> SerializableMemoValue for T
where
    T: TemporalSerializable + 'static,
{
    fn to_payload(
        &self,
        payload_converter: &PayloadConverter,
    ) -> Result<Payload, PayloadConversionError> {
        payload_converter.to_payload(
            &SerializationContext {
                data: &SerializationContextData::Workflow,
                converter: payload_converter,
            },
            self,
        )
    }
}

#[derive(Clone, derive_more::Debug)]
enum MemoValue {
    #[debug("Serializable(...)")]
    Serializable(#[debug(skip)] Rc<dyn SerializableMemoValue>),
    Decoded(Payload),
    Removed,
}

pub(crate) struct EncodedMemo {
    pub(crate) fields: HashMap<String, Payload>,
    pub(crate) local_updates: Vec<(String, Option<Payload>)>,
}

/// A collection of typed workflow memo values.
///
/// Values added with [`insert`](Self::insert) are converted only when a command is created. Values
/// received from the server are decoded only when requested with [`get`](Self::get).
#[derive(Clone, derive_more::Debug, Default)]
#[non_exhaustive]
pub struct Memo {
    values: BTreeMap<String, MemoValue>,
    #[debug(skip)]
    payload_converter: Option<PayloadConverter>,
}

impl Memo {
    /// Create an empty memo.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add or replace a memo value.
    pub fn insert<T>(&mut self, key: impl Into<String>, value: T) -> &mut Self
    where
        T: TemporalSerializable + 'static,
    {
        self.values
            .insert(key.into(), MemoValue::Serializable(Rc::new(value)));
        self
    }

    /// Remove a memo value when this memo is used with a workflow memo upsert.
    pub fn remove(&mut self, key: impl Into<String>) -> &mut Self {
        self.values.insert(key.into(), MemoValue::Removed);
        self
    }

    /// Decode a memo value as `T`, returning `None` when the key is absent.
    pub fn get<T: TemporalDeserializable + 'static>(
        &self,
        key: &str,
    ) -> Result<Option<T>, PayloadConversionError> {
        let Some(value) = self.values.get(key) else {
            return Ok(None);
        };
        let MemoValue::Decoded(payload) = value else {
            return match value {
                MemoValue::Removed => Ok(None),
                MemoValue::Serializable(_) => Err(PayloadConversionError::WrongEncoding),
                MemoValue::Decoded(_) => unreachable!(),
            };
        };
        let payload_converter = self
            .payload_converter
            .as_ref()
            .ok_or(PayloadConversionError::WrongEncoding)?;
        payload_converter
            .from_payload(
                &SerializationContext {
                    data: &SerializationContextData::Workflow,
                    converter: payload_converter,
                },
                payload.clone(),
            )
            .map(Some)
    }

    /// Returns whether the memo contains `key`.
    pub fn contains_key(&self, key: &str) -> bool {
        self.values
            .get(key)
            .is_some_and(|value| !matches!(value, MemoValue::Removed))
    }

    /// Returns the number of memo entries.
    pub fn len(&self) -> usize {
        self.values
            .values()
            .filter(|value| !matches!(value, MemoValue::Removed))
            .count()
    }

    /// Returns whether the memo has no entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Iterates over memo keys.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.values.iter().filter_map(|(key, value)| {
            (!matches!(value, MemoValue::Removed)).then_some(key.as_str())
        })
    }

    /// Returns a codec-decoded payload without applying payload conversion.
    pub fn raw_value(&self, key: &str) -> Option<&Payload> {
        match self.values.get(key) {
            Some(MemoValue::Decoded(payload)) => Some(payload),
            _ => None,
        }
    }

    pub(crate) fn from_proto(raw: Option<ProtoMemo>, payload_converter: PayloadConverter) -> Self {
        Self {
            values: raw
                .unwrap_or_default()
                .fields
                .into_iter()
                .map(|(key, payload)| (key, MemoValue::Decoded(payload)))
                .collect(),
            payload_converter: Some(payload_converter),
        }
    }

    pub(crate) fn encode(
        &self,
        payload_converter: &PayloadConverter,
    ) -> Result<EncodedMemo, PayloadConversionError> {
        let mut fields = HashMap::with_capacity(self.values.len());
        let mut local_updates = Vec::with_capacity(self.values.len());
        for (key, value) in &self.values {
            match value {
                MemoValue::Serializable(value) => {
                    let payload = value.to_payload(payload_converter)?;
                    fields.insert(key.clone(), payload.clone());
                    local_updates.push((key.clone(), Some(payload)));
                }
                MemoValue::Decoded(payload) => {
                    fields.insert(key.clone(), payload.clone());
                    local_updates.push((key.clone(), Some(payload.clone())));
                }
                MemoValue::Removed => {
                    fields.insert(key.clone(), Payload::default());
                    local_updates.push((key.clone(), None));
                }
            }
        }
        Ok(EncodedMemo {
            fields,
            local_updates,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct TestValue(u32);

    impl TemporalSerializable for TestValue {
        fn to_payload(
            &self,
            _context: &SerializationContext<'_>,
        ) -> Result<Payload, PayloadConversionError> {
            Ok(Payload {
                metadata: HashMap::from([("encoding".to_owned(), b"test/u32".to_vec())]),
                data: self.0.to_le_bytes().to_vec(),
                ..Default::default()
            })
        }
    }

    impl TemporalDeserializable for TestValue {
        fn from_payload(
            _context: &SerializationContext<'_>,
            payload: Payload,
        ) -> Result<Self, PayloadConversionError> {
            if payload.metadata.get("encoding").map(Vec::as_slice) != Some(b"test/u32") {
                return Err(PayloadConversionError::WrongEncoding);
            }
            let data: [u8; 4] = payload.data.try_into().map_err(|_| {
                PayloadConversionError::EncodingError(
                    std::io::Error::other("test value must contain four bytes").into(),
                )
            })?;
            Ok(Self(u32::from_le_bytes(data)))
        }
    }

    #[test]
    fn memo_roundtrips_heterogeneous_values_with_active_converter() {
        let payload_converter = PayloadConverter::default();
        let mut memo = Memo::new();
        memo.insert("custom", TestValue(7))
            .insert("serde", "hello".to_string());

        let encoded = memo.encode(&payload_converter).unwrap();
        let decoded = Memo::from_proto(
            Some(ProtoMemo {
                fields: encoded.fields,
            }),
            payload_converter,
        );

        assert_eq!(
            decoded.get::<TestValue>("custom").unwrap(),
            Some(TestValue(7))
        );
        assert_eq!(
            decoded.get::<String>("serde").unwrap(),
            Some("hello".to_string())
        );
        assert_eq!(decoded.get::<String>("missing").unwrap(), None);
        assert_eq!(decoded.len(), 2);
        assert!(decoded.contains_key("custom"));
        assert!(decoded.raw_value("custom").is_some());
        let mut keys: Vec<_> = decoded.clone().keys().map(str::to_owned).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["custom", "serde"]);
    }

    #[test]
    fn memo_removal_uses_wire_tombstone_but_is_absent_locally() {
        let mut memo = Memo::new();
        memo.remove("old");

        assert!(!memo.contains_key("old"));
        assert!(memo.is_empty());
        assert_eq!(memo.get::<String>("old").unwrap(), None);

        let encoded = memo.encode(&PayloadConverter::default()).unwrap();
        assert_eq!(encoded.fields.get("old"), Some(&Payload::default()));
        assert_eq!(encoded.local_updates, vec![("old".to_string(), None)]);
    }

    #[test]
    fn outbound_values_are_not_decoded_before_encoding() {
        let mut memo = Memo::new();
        memo.insert("value", TestValue(7));

        assert!(matches!(
            memo.get::<TestValue>("value"),
            Err(PayloadConversionError::WrongEncoding)
        ));
        assert!(memo.raw_value("value").is_none());
    }
}
