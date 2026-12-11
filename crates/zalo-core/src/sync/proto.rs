//! Decoder protobuf tối thiểu cho `proto.Sync2.*` của Zalo.
//!
//! Giải mã các trường wire-format protobuf cho `Sync2.Message` và `Sync2.Conversation`;
//! phục vụ đồng bộ lịch sử tin nhắn và danh sách hội thoại.

use crate::error::{Result, ZaloApiError};

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, i: 0 }
    }
    fn done(&self) -> bool {
        self.i >= self.b.len()
    }
    fn varint(&mut self) -> Result<u64> {
        let mut out = 0u64;
        let mut shift = 0;
        loop {
            if self.i >= self.b.len() || shift > 63 {
                return Err(ZaloApiError::Crypto("pb varint lỗi".into()));
            }
            let x = self.b[self.i];
            self.i += 1;
            out |= ((x & 0x7f) as u64) << shift;
            if x & 0x80 == 0 {
                return Ok(out);
            }
            shift += 7;
        }
    }
    fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.varint()? as usize;
        if self.i + n > self.b.len() {
            return Err(ZaloApiError::Crypto("pb length lỗi".into()));
        }
        let out = &self.b[self.i..self.i + n];
        self.i += n;
        Ok(out)
    }
    fn skip(&mut self, wire: u64) -> Result<()> {
        match wire {
            0 => {
                self.varint()?;
            }
            1 => self.i += 8,
            2 => {
                let n = self.varint()? as usize;
                self.i += n;
            }
            5 => self.i += 4,
            _ => return Err(ZaloApiError::Crypto(format!("pb wire {wire}"))),
        }
        if self.i > self.b.len() {
            return Err(ZaloApiError::Crypto("pb vượt biên".into()));
        }
        Ok(())
    }
}

fn string(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).to_string()
}

#[derive(Debug, Default, Clone)]
pub struct SyncChunk {
    pub platform: u64,
    pub partitions: Vec<Partition>,
}

#[derive(Debug, Default, Clone)]
pub struct Partition {
    pub id: String,
    pub messages: Vec<SyncMessage>,
}

#[derive(Debug, Default, Clone)]
pub struct SyncMessage {
    pub sender_id: String,
    pub client_id: u64,
    pub msg_status: u64,
    pub msg_type: i32,
    pub timestamp: u64,
    pub global_id: String,
    pub content: String,
    pub meta: Option<MetaData>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Mention {
    pub uid: String,
    pub pos: i32,
    pub len: i32,
    pub mention_type: i32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Reference {
    pub ref_type: i32,
    pub data: String,
}

#[derive(Debug, Default, Clone)]
pub struct MetaData {
    pub attaches: Vec<Attach>,
    pub mentions: Vec<Mention>,
    pub reference: Option<Reference>,
    pub quote: Option<Quote>,
    pub property: Option<Properties>,
    pub ttl: Option<u64>,
}

#[derive(Debug, Default, Clone)]
pub struct Properties {
    pub size: i32,
    pub color: i32,
    pub prop_type: i32,
    pub sub_type: i32,
    pub ext: String,
}

#[derive(Debug, Default, Clone)]
pub struct Attach {
    pub att_type: String,
    pub ext_info: String,
    pub action: String,
    pub params: String,
    pub title: String,
    pub href: String,
    pub thumb: String,
    pub description: String,
    pub cat_id: i32,
    pub id: i32,
    pub extra: String,
    pub remains: String,
    pub zinstant_data: String,
    pub zinstant_msg: String,
}

#[derive(Debug, Default, Clone)]
pub struct Quote {
    pub attach: String,
    pub owner_id: String,
    pub ts: i64,
    pub from_d: String,
    pub cli_msg_id: u64,
    pub global_msg_id: String,
    pub msg: String,
    pub cli_msg_type: i32,
    pub ttl: u64,
    pub partial_quote: String,
}

pub fn parse_message_chunk(b: &[u8]) -> Result<SyncChunk> {
    let mut out = SyncChunk::default();
    let mut r = Reader::new(b);
    while !r.done() {
        let key = r.varint()?;
        let field = key >> 3;
        let wire = key & 7;
        match (field, wire) {
            (1, 0) => out.platform = r.varint()?,
            (2, 2) => out.partitions.push(parse_partition(r.bytes()?)?),
            _ => r.skip(wire)?,
        }
    }
    Ok(out)
}

fn parse_partition(b: &[u8]) -> Result<Partition> {
    let mut out = Partition::default();
    let mut r = Reader::new(b);
    while !r.done() {
        let key = r.varint()?;
        match (key >> 3, key & 7) {
            (1, 2) => out.id = string(r.bytes()?),
            (2, 2) => out.messages.push(parse_message(r.bytes()?)?),
            (_, w) => r.skip(w)?,
        }
    }
    Ok(out)
}

fn parse_message(b: &[u8]) -> Result<SyncMessage> {
    let mut out = SyncMessage::default();
    let mut r = Reader::new(b);
    while !r.done() {
        let key = r.varint()?;
        match (key >> 3, key & 7) {
            (1, 2) => out.sender_id = string(r.bytes()?),
            (2, 0) => out.client_id = r.varint()?,
            (3, 0) => out.msg_status = r.varint()?,
            (4, 0) => out.msg_type = r.varint()? as i32,
            (5, 0) => out.timestamp = r.varint()?,
            (6, 0) => out.global_id = r.varint()?.to_string(),
            (7, 2) => out.content = string(r.bytes()?),
            (8, 2) => out.meta = Some(parse_meta(r.bytes()?)?),
            (_, w) => r.skip(w)?,
        }
    }
    Ok(out)
}

fn parse_meta(b: &[u8]) -> Result<MetaData> {
    let mut out = MetaData::default();
    let mut r = Reader::new(b);
    while !r.done() {
        let key = r.varint()?;
        match (key >> 3, key & 7) {
            (1, 2) => out.attaches.push(parse_attach(r.bytes()?)?),
            (2, 2) => out.mentions.push(parse_mention(r.bytes()?)?),
            (3, 2) => out.reference = Some(parse_reference(r.bytes()?)?),
            (4, 2) => out.quote = Some(parse_quote(r.bytes()?)?),
            (5, 2) => out.property = Some(parse_properties(r.bytes()?)?),
            (6, 0) => out.ttl = Some(r.varint()?),
            (_, w) => r.skip(w)?,
        }
    }
    Ok(out)
}

fn parse_mention(b: &[u8]) -> Result<Mention> {
    let mut out = Mention::default();
    let mut r = Reader::new(b);
    while !r.done() {
        let key = r.varint()?;
        match (key >> 3, key & 7) {
            (1, 2) => out.uid = string(r.bytes()?),
            (2, 0) => out.pos = r.varint()? as i32,
            (3, 0) => out.len = r.varint()? as i32,
            (4, 0) => out.mention_type = r.varint()? as i32,
            (_, w) => r.skip(w)?,
        }
    }
    Ok(out)
}

fn parse_reference(b: &[u8]) -> Result<Reference> {
    let mut out = Reference::default();
    let mut r = Reader::new(b);
    while !r.done() {
        let key = r.varint()?;
        match (key >> 3, key & 7) {
            (1, 0) => out.ref_type = r.varint()? as i32,
            (2, 2) => out.data = string(r.bytes()?),
            (_, w) => r.skip(w)?,
        }
    }
    Ok(out)
}

fn parse_properties(b: &[u8]) -> Result<Properties> {
    let mut out = Properties::default();
    let mut r = Reader::new(b);
    while !r.done() {
        let key = r.varint()?;
        match (key >> 3, key & 7) {
            (1, 0) => out.size = r.varint()? as i32,
            (2, 0) => out.color = r.varint()? as i32,
            (3, 0) => out.prop_type = r.varint()? as i32,
            (4, 0) => out.sub_type = r.varint()? as i32,
            (5, 2) => out.ext = string(r.bytes()?),
            (_, w) => r.skip(w)?,
        }
    }
    Ok(out)
}

fn parse_attach(b: &[u8]) -> Result<Attach> {
    let mut out = Attach::default();
    let mut r = Reader::new(b);
    while !r.done() {
        let key = r.varint()?;
        match (key >> 3, key & 7) {
            (1, 2) => out.att_type = string(r.bytes()?),
            (2, 2) => out.ext_info = string(r.bytes()?),
            (3, 2) => out.action = string(r.bytes()?),
            (4, 2) => out.params = string(r.bytes()?),
            (5, 2) => out.title = string(r.bytes()?),
            (6, 2) => out.href = string(r.bytes()?),
            (7, 2) => out.thumb = string(r.bytes()?),
            (8, 2) => out.description = string(r.bytes()?),
            (9, 0) => out.cat_id = r.varint()? as i32,
            (10, 0) => out.id = r.varint()? as i32,
            (11, 2) => out.extra = string(r.bytes()?),
            (12, 2) => out.remains = string(r.bytes()?),
            (13, 2) => out.zinstant_data = string(r.bytes()?),
            (14, 2) => out.zinstant_msg = string(r.bytes()?),
            (_, w) => r.skip(w)?,
        }
    }
    Ok(out)
}

fn parse_quote(b: &[u8]) -> Result<Quote> {
    let mut out = Quote::default();
    let mut r = Reader::new(b);
    while !r.done() {
        let key = r.varint()?;
        match (key >> 3, key & 7) {
            (1, 2) => out.attach = string(r.bytes()?),
            (2, 2) => out.owner_id = string(r.bytes()?),
            (3, 0) => out.ts = r.varint()? as i64,
            (4, 2) => out.from_d = string(r.bytes()?),
            (5, 0) => out.cli_msg_id = r.varint()?,
            (6, 0) => out.global_msg_id = r.varint()?.to_string(),
            (7, 2) => out.msg = string(r.bytes()?),
            (8, 0) => out.cli_msg_type = r.varint()? as i32,
            (9, 0) => out.ttl = r.varint()?,
            (10, 2) => out.partial_quote = string(r.bytes()?),
            (_, w) => r.skip(w)?,
        }
    }
    Ok(out)
}

#[derive(Debug, Default, Clone)]
pub struct ConversationChunk {
    pub platform: u64,
    pub conversations: Vec<Conversation>,
}

#[derive(Debug, Default, Clone)]
pub struct Conversation {
    pub conv_id: String,
    pub conv_type: u64,
    pub responded_by_me: bool,
    pub last_ts: u64,
    pub last_global_id: String,
    pub last_client_id: u64,
}

pub fn parse_conversation_chunk(b: &[u8]) -> Result<ConversationChunk> {
    let mut out = ConversationChunk::default();
    let mut r = Reader::new(b);
    while !r.done() {
        let key = r.varint()?;
        match (key >> 3, key & 7) {
            (1, 0) => out.platform = r.varint()?,
            (2, 2) => out.conversations.push(parse_conversation(r.bytes()?)?),
            (_, w) => r.skip(w)?,
        }
    }
    Ok(out)
}

fn parse_conversation(b: &[u8]) -> Result<Conversation> {
    let mut out = Conversation::default();
    let mut r = Reader::new(b);
    while !r.done() {
        let key = r.varint()?;
        match (key >> 3, key & 7) {
            (1, 2) => out.conv_id = string(r.bytes()?),
            (2, 0) => out.conv_type = r.varint()?,
            (3, 0) => out.responded_by_me = r.varint()? != 0,
            (4, 0) => out.last_ts = r.varint()?,
            (5, 0) => out.last_global_id = r.varint()?.to_string(),
            (6, 0) => out.last_client_id = r.varint()?,
            (_, w) => r.skip(w)?,
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_varint(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn push_len(out: &mut Vec<u8>, field: u64, data: &[u8]) {
        push_varint(out, (field << 3) | 2);
        push_varint(out, data.len() as u64);
        out.extend_from_slice(data);
    }

    fn push_int(out: &mut Vec<u8>, field: u64, val: u64) {
        push_varint(out, field << 3);
        push_varint(out, val);
    }

    #[test]
    fn parse_meta_decodes_mentions_and_reference_fields() {
        let mut mention = Vec::new();
        push_len(&mut mention, 1, b"GID_TEST_USER");
        push_int(&mut mention, 2, 5);
        push_int(&mut mention, 3, 4);
        push_int(&mut mention, 4, 1);

        let mut reference = Vec::new();
        push_int(&mut reference, 1, 2);
        push_len(&mut reference, 2, br#"{"ref":"ok"}"#);

        let mut meta = Vec::new();
        push_len(&mut meta, 2, &mention);
        push_len(&mut meta, 3, &reference);
        push_int(&mut meta, 6, 3600);

        let parsed = parse_meta(&meta).expect("parse_meta");
        assert_eq!(
            parsed.mentions,
            vec![Mention {
                uid: "GID_TEST_USER".into(),
                pos: 5,
                len: 4,
                mention_type: 1,
            }]
        );
        assert_eq!(
            parsed.reference,
            Some(Reference {
                ref_type: 2,
                data: r#"{"ref":"ok"}"#.into(),
            })
        );
        assert_eq!(parsed.ttl, Some(3600));
    }
}
