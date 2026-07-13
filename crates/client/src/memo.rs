use temporalio_common::{
    data_converters::{
        GenericPayloadConverter, PayloadConversionError, PayloadConverter, SerializationContext,
        SerializationContextData, TemporalDeserializable,
    },
    protos::temporal::api::common::v1::{Memo as ProtoMemo, Payload},
};

/// A collection of codec-decoded memo payloads that are deserialized on access.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Memo {
    raw: ProtoMemo,
    payload_converter: PayloadConverter,
    context: SerializationContextData,
}

impl Memo {
    pub(crate) fn new(
        raw: Option<ProtoMemo>,
        payload_converter: PayloadConverter,
        context: SerializationContextData,
    ) -> Self {
        Self {
            raw: raw.unwrap_or_default(),
            payload_converter,
            context,
        }
    }

    /// Decode a memo value as `T`, returning `None` when the key is absent.
    pub fn get<T: TemporalDeserializable + 'static>(
        &self,
        key: &str,
    ) -> Result<Option<T>, PayloadConversionError> {
        let Some(payload) = self.raw.fields.get(key) else {
            return Ok(None);
        };
        self.payload_converter
            .from_payload(
                &SerializationContext {
                    data: &self.context,
                    converter: &self.payload_converter,
                },
                payload.clone(),
            )
            .map(Some)
    }

    /// Returns whether the memo contains `key`.
    pub fn contains_key(&self, key: &str) -> bool {
        self.raw.fields.contains_key(key)
    }

    /// Returns the number of memo entries.
    pub fn len(&self) -> usize {
        self.raw.fields.len()
    }

    /// Returns whether the memo has no entries.
    pub fn is_empty(&self) -> bool {
        self.raw.fields.is_empty()
    }

    /// Iterates over memo keys.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.raw.fields.keys().map(String::as_str)
    }

    /// Returns the underlying payload without applying payload conversion.
    pub fn raw_value(&self, key: &str) -> Option<&Payload> {
        self.raw.fields.get(key)
    }

    /// Access the underlying memo protobuf.
    pub fn raw(&self) -> &ProtoMemo {
        &self.raw
    }

    /// Consume this wrapper and return the underlying memo protobuf.
    pub fn into_raw(self) -> ProtoMemo {
        self.raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use temporalio_common::data_converters::{SerializationContext, TemporalSerializable};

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
    fn memo_decodes_multiple_custom_values_and_clones() {
        let payload_converter = PayloadConverter::UseWrappers;
        let context = SerializationContext {
            data: &SerializationContextData::Workflow,
            converter: &payload_converter,
        };
        let first = payload_converter
            .to_payload(&context, &TestValue(7))
            .unwrap();
        let second = payload_converter
            .to_payload(&context, &TestValue(11))
            .unwrap();
        let raw = ProtoMemo {
            fields: HashMap::from([
                ("first".to_owned(), first.clone()),
                ("second".to_owned(), second),
            ]),
        };
        let memo = Memo::new(
            Some(raw.clone()),
            payload_converter,
            SerializationContextData::Workflow,
        );
        let cloned = memo.clone();

        assert_eq!(memo.len(), 2);
        assert!(memo.contains_key("first"));
        assert_eq!(memo.raw_value("first"), Some(&first));
        assert_eq!(memo.get::<TestValue>("first").unwrap(), Some(TestValue(7)));
        assert_eq!(
            cloned.get::<TestValue>("second").unwrap(),
            Some(TestValue(11))
        );
        let mut keys: Vec<_> = memo.keys().collect();
        keys.sort_unstable();
        assert_eq!(keys, ["first", "second"]);
        assert_eq!(memo.raw(), &raw);
        assert_eq!(memo.into_raw(), raw);
    }

    #[test]
    fn memo_handles_missing_empty_mismatched_and_malformed_values() {
        let payload_converter = PayloadConverter::UseWrappers;
        let empty = Memo::new(
            None,
            payload_converter.clone(),
            SerializationContextData::Workflow,
        );
        assert!(empty.is_empty());
        assert_eq!(empty.get::<TestValue>("missing").unwrap(), None);

        let context = SerializationContext {
            data: &SerializationContextData::Workflow,
            converter: &payload_converter,
        };
        let valid = payload_converter
            .to_payload(&context, &TestValue(7))
            .unwrap();
        let malformed = Payload {
            metadata: HashMap::from([("encoding".to_owned(), b"test/u32".to_vec())]),
            data: vec![1],
            ..Default::default()
        };
        let memo = Memo::new(
            Some(ProtoMemo {
                fields: HashMap::from([
                    ("valid".to_owned(), valid),
                    ("malformed".to_owned(), malformed),
                ]),
            }),
            payload_converter,
            SerializationContextData::Workflow,
        );

        assert!(memo.get::<String>("valid").is_err());
        assert!(matches!(
            memo.get::<TestValue>("malformed"),
            Err(PayloadConversionError::EncodingError(_))
        ));
    }
}
