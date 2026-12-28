//! Message framing (01 §7.2): a big-endian u32 length, then so many bytes of UTF-8 JSON, at least
//! one.

use bytes::{Bytes, BytesMut};
use tokio_util::codec::{Decoder, Encoder, LengthDelimitedCodec};

use crate::IpcError;

#[derive(Debug, Clone)]
pub struct FrameCodec {
    inner: LengthDelimitedCodec,
}

impl FrameCodec {
    /// `longest`: how many bytes a frame may have. Both ends of a channel know it from its schema.
    #[must_use]
    pub fn new(longest: usize) -> Self {
        let inner = LengthDelimitedCodec::builder()
            .length_field_length(4)
            .big_endian()
            .max_frame_length(longest)
            .new_codec();
        Self { inner }
    }
}

fn protocol(error: &std::io::Error) -> IpcError {
    IpcError::Protocol(error.to_string())
}

impl Decoder for FrameCodec {
    type Item = BytesMut;
    type Error = IpcError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<BytesMut>, IpcError> {
        let Some(frame) = self.inner.decode(src).map_err(|e| protocol(&e))? else {
            return Ok(None);
        };
        if frame.is_empty() {
            return Err(IpcError::Protocol("empty frame".to_owned()));
        }
        if std::str::from_utf8(&frame).is_err() {
            return Err(IpcError::Protocol("frame is not valid UTF-8".to_owned()));
        }
        Ok(Some(frame))
    }
}

impl Encoder<Bytes> for FrameCodec {
    type Error = IpcError;

    fn encode(&mut self, item: Bytes, dst: &mut BytesMut) -> Result<(), IpcError> {
        if item.is_empty() {
            return Err(IpcError::Protocol("empty frame".to_owned()));
        }
        self.inner.encode(item, dst).map_err(|e| protocol(&e))
    }
}
