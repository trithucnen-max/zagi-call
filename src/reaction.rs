//! Bộ tổng hợp trạng thái cảm xúc (reaction) thuần Rust trên tin nhắn.
//!
//! Bất khả xâm phạm của hành vi Zalo:
//! - **Một người đúng một cảm xúc** trên mỗi tin: server gửi *thay thế* chứ
//!   không cộng dồn → gỡ uid khỏi mọi nhóm icon rồi mới thêm vào nhóm mới.
//! - Icon rỗng (hoặc `removed = true`) = gỡ cảm xúc.
//! - Chỉ sửa mảng tin nhắn đang có trong RAM — **không reload history**.
//! - Event match cả `msgId` lẫn `cliMsgId` (tin optimistic chưa có id server).
//!
//! Module thuần Rust + `serde_json`, tách biệt khỏi tầng hiển thị nên kiểm thử đơn vị trực tiếp.
#![allow(dead_code)]

use crate::api::{reaction_emoji, Message, Reaction};

/// Mã tim dùng cho nút like nhanh (toggle).
pub const HEART: &str = "/-heart";

/// Chuẩn hoá mã cảm xúc: server thỉnh thoảng trả khoá kèm space cuối
/// (`":-(( "`). Cần cắt khoảng trắng thừa trước khi tra sprite và giữ khoá chuẩn hoá
/// trong state để reducer idempotent.
pub fn norm_icon(icon: &str) -> &str {
    icon.trim()
}

// ---------------------------------------------------------------------------
// Event parsing (giữ nguyên protocol chat-event, chỉ đọc)
// ---------------------------------------------------------------------------

/// View mượn từ payload `chat-event {type:"reaction", thread_id, msg_id,
/// icon, uid, removed}` của backend (`crates/zalo-app/src/live.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReactionEvent<'a> {
    pub thread_id: &'a str,
    pub msg_id: &'a str,
    pub icon: &'a str,
    pub uid: &'a str,
    /// thiếu field `removed` → suy ra từ icon rỗng (same semantics as live.rs).
    pub removed: bool,
}

impl<'a> ReactionEvent<'a> {
    /// `None` khi payload không phải sự kiện reaction.
    pub fn from_value(v: &'a serde_json::Value) -> Option<Self> {
        if v.get("type").and_then(|x| x.as_str()) != Some("reaction") {
            return None;
        }
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("");
        let icon = s("icon");
        let removed = v
            .get("removed")
            .and_then(|x| x.as_bool())
            .unwrap_or(icon.is_empty());
        Some(Self {
            thread_id: s("thread_id"),
            msg_id: s("msg_id"),
            icon,
            uid: s("uid"),
            removed,
        })
    }
}

// ---------------------------------------------------------------------------
// Reducer realtime
// ---------------------------------------------------------------------------

/// Apply sự kiện reaction vào **danh sách tin của đúng một thread**.
///
/// - `messages`: danh sách tin đang render của `thread_id` (caller bảo đảm
///   quyền sở hữu; dùng `apply_reaction_active` nếu chưa chắc thread là active).
/// - `msg_id`: id server (`gMsgID`) **hoặc** `cliMsgId` — match cả hai, vì tin
///   optimistic chỉ có cli id cho tới khi history reload.
/// - Trả `true` nếu có ít nhất một tin khớp (dù nội dung không đổi — echo trùng
///   lặp idempotent). `false` = không tìm thấy tin → caller có thể lên lịch
///   fallback reload *một lần*, không reload mọi event.
pub fn apply_reaction_event(
    messages: &mut [Message],
    thread_id: &str,
    msg_id: &str,
    icon: &str,
    uid: &str,
    removed: bool,
) -> bool {
    // thread_id không có mặt trên Message (cache một danh sách active duy nhất)
    // → giữ tham số cho đồng bộ protocol + guard dữ kiện rỗng.
    if thread_id.is_empty() || msg_id.is_empty() || uid.is_empty() {
        return false;
    }
    let icon = norm_icon(icon).to_string();
    let mut hit = false;
    for m in messages.iter_mut() {
        if !matches_msg_id(m, msg_id) {
            continue;
        }
        hit = true;
        if removed || icon.is_empty() {
            // Gỡ toàn bộ cảm xúc của uid trên tin này (chuẩn hành vi rIcon="" / rType=-1 của Zalo).
            for r in m.reactions.iter_mut() {
                r.uids.retain(|u| u != uid);
            }
            m.reactions.retain(|r| !r.uids.is_empty());
        } else {
            // Cộng dồn từng lượt thả của uid (Zalo cho phép 1 người spam nhiều lần cùng 1 icon
            // và giữ đồng thời nhiều loại cảm xúc khác nhau trên cùng 1 tin).
            if let Some(group) = m
                .reactions
                .iter_mut()
                .find(|r| norm_icon(&r.icon) == icon)
            {
                group.uids.push(uid.to_string());
            } else {
                m.reactions.push(Reaction {
                    icon: icon.clone(),
                    emoji: reaction_emoji(&icon).to_string(),
                    count: 1,
                    users: String::new(),
                    uids: vec![uid.to_string()],
                });
            }
        }
        rebuild(m);
    }
    hit
}

/// Reducer có cổng thread: chỉ áp dụng khi event thuộc thread đang mở
/// (thread không active → no-op; DB backend đã lưu, history lần sau đúng).
pub fn apply_reaction_active(
    active_thread: Option<&str>,
    messages: &mut [Message],
    ev: &ReactionEvent<'_>,
) -> bool {
    if ev.thread_id.is_empty() || active_thread != Some(ev.thread_id) {
        return false;
    }
    apply_reaction_event(
        messages,
        ev.thread_id,
        ev.msg_id,
        ev.icon,
        ev.uid,
        ev.removed,
    )
}

fn matches_msg_id(m: &Message, msg_id: &str) -> bool {
    // `Message.id` fallback sang cliMsgId lúc parse (api.rs) nên so cli_id rỗng
    // sẽ tự khớp — chặn bằng isEmpty trước.
    m.id == msg_id || (!m.cli_id.is_empty() && m.cli_id == msg_id)
}

/// Chuẩn hoá lại mảng phản ứng sau mutate: gộp nhóm trùng mã, GIỮ số lượt thả lặp
/// theo từng uid (Zalo cho phép 1 người thả >1 lần cùng 1 icon), xoá nhóm rỗng,
/// tính lại count/users/emoji, sort count giảm dần.
fn rebuild(m: &mut Message) {
    let names = m.reaction_users.clone();
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for r in &m.reactions {
        let code = norm_icon(&r.icon).to_string();
        if code.is_empty() {
            continue;
        }
        let entry = groups.iter_mut().find(|(c, _)| *c == code);
        let bucket = match entry {
            Some((_, u)) => u,
            None => {
                groups.push((code.clone(), Vec::new()));
                &mut groups.last_mut().unwrap().1
            }
        };
        for u in &r.uids {
            if !u.is_empty() {
                bucket.push(u.clone());
            }
        }
    }
    groups.retain(|(_, u)| !u.is_empty());
    m.reactions = groups
        .into_iter()
        .map(|(icon, uids)| {
            let mut per_uid: Vec<(String, usize)> = Vec::new();
            for u in &uids {
                if let Some((_, c)) = per_uid.iter_mut().find(|(k, _)| k == u) {
                    *c += 1;
                } else {
                    per_uid.push((u.clone(), 1));
                }
            }
            let users = per_uid
                .iter()
                .map(|(u, c)| {
                    let base = names
                        .get(u)
                        .cloned()
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| "Ai đó".to_string());
                    if *c > 1 {
                        format!("{base} ×{c}")
                    } else {
                        base
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            Reaction {
                users,
                count: uids.len(),
                emoji: reaction_emoji(&icon).to_string(),
                icon,
                uids,
            }
        })
        .collect();
    m.reactions
        .sort_by(|a, b| b.count.cmp(&a.count).then(a.icon.cmp(&b.icon)));
}

// ---------------------------------------------------------------------------
// Truy vấn phục vụ UI (toggle nhanh, nút ✕, pill)
// ---------------------------------------------------------------------------

/// `uid` đã thả `icon` trên tin `messages[msg_index]`?
pub fn has_icon(messages: &[Message], msg_index: usize, uid: &str, icon: &str) -> bool {
    let Some(m) = messages.get(msg_index) else {
        return false;
    };
    if uid.is_empty() {
        return false;
    }
    let icon = norm_icon(icon);
    m.reactions.iter().any(|r| {
        norm_icon(&r.icon) == icon && r.uids.iter().any(|u| u == uid)
    })
}

/// Nút like nhanh: `true` = uid **đã thả tim** trên tin `msg_index` → gửi mã
/// rỗng để gỡ; `false` = chưa → gửi `HEART` (MessageItem.likeQuick của Zalo
/// Linux). Index ngoài phạm vi hoặc uid rỗng coi như chưa thả.
pub fn toggle_heart(messages: &[Message], msg_index: usize, uid: &str) -> bool {
    has_icon(messages, msg_index, uid, HEART)
}

/// Mã cảm xúc mà uid đã thả trên tin `msg_index` (`None` = chưa thả).
/// Nút ✕ trong picker chỉ hiện khi hàm này trả `Some` (trạng thái cảm xúc của chính mình).
pub fn my_reaction(messages: &[Message], msg_index: usize, uid: &str) -> Option<String> {
    let m = messages.get(msg_index)?;
    if uid.is_empty() {
        return None;
    }
    m.reactions
        .iter()
        .find(|r| !r.uids.is_empty() && r.uids.iter().any(|u| u == uid))
        .map(|r| norm_icon(&r.icon).to_string())
}

/// Chặn gọi API khi thiếu định danh: `send_reaction` phía zalo-app **yêu cầu
/// cả** msgId lẫn cliMsgId (`crates/zalo-app/src/chat.rs:664-672`), nên guard
/// phải là AND (đây chính là bug `&&` của react_to cũ).
pub fn can_send_reaction(msg: &Message) -> bool {
    !msg.id.is_empty() && !msg.cli_id.is_empty()
}

// ---------------------------------------------------------------------------
// Viewer modal: người thả theo từng icon
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionGroup {
    pub icon: String,
    pub count: usize,
    pub uids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReactionPerson {
    pub uid: String,
    pub name: String,
    pub codes: Vec<String>,
    /// `(icon_code, tap_count)` chi tiết từng biểu cảm của người này.
    pub counts: Vec<(String, usize)>,
    pub total: usize,
}

/// Nhóm reaction gộp theo mã chuẩn hoá, GIỮ đúng tổng số lượt thả (kể cả khi 1 người
/// spam nhiều lần cùng 1 icon); sort count giảm dần, icon asc.
pub fn reaction_groups(msg: &Message) -> Vec<ReactionGroup> {
    let mut out: Vec<ReactionGroup> = Vec::new();
    for r in &msg.reactions {
        let code = norm_icon(&r.icon).to_string();
        if code.is_empty() {
            continue;
        }
        let uids: Vec<String> = r
            .uids
            .iter()
            .filter(|uid| !uid.is_empty())
            .cloned()
            .collect();
        if uids.is_empty() {
            continue;
        }
        match out.iter_mut().find(|g| g.icon == code) {
            Some(g) => g.uids.extend(uids),
            None => out.push(ReactionGroup {
                icon: code,
                count: 0,
                uids,
            }),
        }
    }
    for g in out.iter_mut() {
        g.count = g.uids.len();
    }
    out.sort_by(|a, b| b.count.cmp(&a.count).then(a.icon.cmp(&b.icon)));
    out
}

/// Tổng số lượt thả cảm xúc trên tin nhắn (cộng dồn trên huy hiệu bong bóng).
pub fn reaction_total(msg: &Message) -> usize {
    reaction_groups(msg).iter().map(|g| g.count).sum()
}

/// Tối đa `limit` icon cho pill (ưu tiên count cao — reactionPreview).
pub fn reaction_preview(msg: &Message, limit: usize) -> Vec<String> {
    reaction_groups(msg)
        .into_iter()
        .take(limit)
        .map(|g| g.icon)
        .collect()
}

/// Rút gọn uid dài khi không có tên (shortUid): ≤8 ký tự giữ nguyên,
/// không có gì → "?"; dài hơn → 6 ký tự + "…".
pub fn short_uid(uid: &str) -> String {
    let t = uid.trim();
    if t.is_empty() {
        return "?".to_string();
    }
    if t.chars().count() <= 8 {
        return t.to_string();
    }
    let head: String = t.chars().take(6).collect();
    format!("{head}…")
}

/// Tên một người thả: map server → tên hội thoại 1-1 → uid rút gọn; đánh dấu
/// "(Bạn)" cho chính mình.
pub fn reaction_name(
    msg: &Message,
    uid: &str,
    self_uid: &str,
    peer_name: &str,
    group_thread: bool,
) -> String {
    let raw = msg
        .reaction_users
        .get(uid)
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let peer = peer_name.trim();
    let base = if !raw.is_empty() {
        raw
    } else if !group_thread && !peer.is_empty() {
        peer.to_string()
    } else {
        short_uid(uid)
    };
    if !self_uid.is_empty() && uid == self_uid {
        format!("{base} (Bạn)")
    } else {
        base
    }
}

/// Danh sách người đã thả cho modal: gộp mã theo uid, sort số icon giảm dần,
/// tên A→B làm tie-break.
pub fn reaction_people(
    msg: &Message,
    self_uid: &str,
    peer_name: &str,
    group_thread: bool,
) -> Vec<ReactionPerson> {
    let mut order: Vec<(String, Vec<(String, usize)>)> = Vec::new();
    for g in reaction_groups(msg) {
        for uid in &g.uids {
            let entry = match order.iter_mut().find(|(u, _)| u == uid) {
                Some(e) => e,
                None => {
                    order.push((uid.clone(), Vec::new()));
                    order.last_mut().unwrap()
                }
            };
            if let Some((_, c)) = entry.1.iter_mut().find(|(ic, _)| ic == &g.icon) {
                *c += 1;
            } else {
                entry.1.push((g.icon.clone(), 1));
            }
        }
    }
    let mut people: Vec<ReactionPerson> = order
        .into_iter()
        .map(|(uid, counts)| {
            let name = reaction_name(msg, &uid, self_uid, peer_name, group_thread);
            let codes = counts.iter().map(|(c, _)| c.clone()).collect();
            let total = counts.iter().map(|(_, n)| *n).sum();
            ReactionPerson {
                uid,
                name,
                codes,
                counts,
                total,
            }
        })
        .collect();
    people.sort_by(|a, b| {
        b.total
            .cmp(&a.total)
            .then(b.codes.len().cmp(&a.codes.len()))
            .then(a.name.cmp(&b.name))
    });
    people
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn reaction_map(entries: &[(&str, &[&str])]) -> Vec<Reaction> {
        let mut out = Vec::new();
        for (icon, uids) in entries {
            out.push(Reaction {
                icon: icon.to_string(),
                emoji: reaction_emoji(icon).to_string(),
                count: uids.len(),
                users: String::new(),
                uids: uids.iter().map(|u| u.to_string()).collect(),
            });
        }
        out
    }

    fn msg(id: &str, cli: &str, reactions: &[(&str, &[&str])]) -> Message {
        Message {
            id: id.to_string(),
            cli_id: cli.to_string(),
            reactions: reaction_map(reactions),
            ..Default::default()
        }
    }

    fn msg_names(
        id: &str,
        cli: &str,
        reactions: &[(&str, &[&str])],
        names: &[(&str, &str)],
    ) -> Message {
        let mut m = msg(id, cli, reactions);
        m.reaction_users = names
            .iter()
            .map(|(u, n)| (u.to_string(), n.to_string()))
            .collect::<HashMap<_, _>>();
        m
    }

    fn group<'a>(m: &'a Message, icon: &str) -> Option<&'a Reaction> {
        m.reactions.iter().find(|r| norm_icon(&r.icon) == icon)
    }

    // -- add -----------------------------------------------------------------

    #[test]
    fn add_tao_nhom_moi() {
        let mut list = vec![msg("42", "c42", &[])];
        assert!(apply_reaction_event(&mut list, "t1", "42", "/-heart", "u1", false));
        let g = group(&list[0], "/-heart").expect("nhóm heart");
        assert_eq!(g.uids, vec!["u1".to_string()]);
        assert_eq!(g.count, 1);
        assert_eq!(g.emoji, "❤️");
    }

    #[test]
    fn add_khop_theo_cli_id() {
        // Tin optimistic: id server chưa về, event mang gMsgID = id, nhưng có
        // tin chỉ khớp được qua cliMsgId.
        let mut list = vec![msg("srv-9", "cli-9", &[])];
        assert!(apply_reaction_event(&mut list, "t1", "cli-9", ":>", "u1", false));
        assert!(group(&list[0], ":>").is_some());
    }

    // -- stack across icons & multi-tap per user (Zalo behavior) ---------------

    #[test]
    fn cong_don_nhieu_icon_va_nhieu_luot_moi_nguoi() {
        let mut list = vec![msg("42", "c42", &[("/-strong", &["u1", "u2"])])];
        assert!(apply_reaction_event(&mut list, "t1", "42", "/-heart", "u1", false));
        // u1 giữ cả /-strong lẫn /-heart; u2 giữ /-strong → tổng 3 lượt.
        let strong = group(&list[0], "/-strong").expect("strong giữ u1, u2");
        assert_eq!(strong.uids, vec!["u1".to_string(), "u2".to_string()]);
        let heart = group(&list[0], "/-heart").unwrap();
        assert_eq!(heart.uids, vec!["u1".to_string()]);
        assert_eq!(reaction_total(&list[0]), 3);
    }

    #[test]
    fn chuan_hoa_ma_dac_biet_dau_cach_khi_cong_don() {
        // Server có thể gửi " :-(( " kèm space; state phải chuẩn hoá để event
        // ":-(( " lần sau gộp chung nhóm (count = 2) chứ không mở nhóm mới.
        let mut list = vec![msg("42", "c42", &[(" :-(( ", &["u1"])])];
        assert!(apply_reaction_event(&mut list, "t1", "42", ":-(( ", "u1", false));
        assert_eq!(list[0].reactions.len(), 1);
        assert_eq!(group(&list[0], ":-((").unwrap().count, 2);
    }

    // -- remove ---------------------------------------------------------------

    #[test]
    fn removed_xoa_uid_khoi_nhom() {
        let mut list = vec![msg("42", "c42", &[("/-heart", &["u1", "u2"])])];
        assert!(apply_reaction_event(&mut list, "t1", "42", "/-heart", "u1", true));
        let g = group(&list[0], "/-heart").unwrap();
        assert_eq!(g.uids, vec!["u2".to_string()]);
        assert_eq!(g.count, 1);
    }

    #[test]
    fn icon_rong_xoa_het_khong_can_removed() {
        let mut list = vec![msg("42", "c42", &[("/-heart", &["u1"]), (":>", &["u1"])])];
        assert!(apply_reaction_event(&mut list, "t1", "42", "", "u1", false));
        assert!(list[0].reactions.is_empty(), "uid mất mọi icon thì nhóm rỗng bị xoá");
    }

    #[test]
    fn removed_xoa_du_co_icon() {
        let mut list = vec![msg("42", "c42", &[(":o", &["u1"])])];
        assert!(apply_reaction_event(&mut list, "t1", "42", ":o", "u1", true));
        assert!(list[0].reactions.is_empty());
    }

    // -- self toggle ------------------------------------------------------------

    #[test]
    fn toggle_heart_huong_tra_ve() {
        let mut list = vec![msg("42", "c42", &[])];
        // Chưa thả → false (caller gửi "/-heart").
        assert!(!toggle_heart(&list, 0, "me"));
        // Thả tim xong → true (caller gửi "" để gỡ).
        apply_reaction_event(&mut list, "t1", "42", HEART, "me", false);
        assert!(toggle_heart(&list, 0, "me"));
        // Gỡ → quay lại false.
        apply_reaction_event(&mut list, "t1", "42", HEART, "me", true);
        assert!(!toggle_heart(&list, 0, "me"));
    }

    #[test]
    fn toggle_heart_khong_tinh_icon_khac() {
        let list = vec![msg("42", "c42", &[(":>", &["me"])])];
        assert!(!toggle_heart(&list, 0, "me"), "đang haha không phải là đã thả tim");
        assert_eq!(my_reaction(&list, 0, "me").as_deref(), Some(":>"));
    }

    #[test]
    fn my_reaction_trong_voi_uid_la_hoac_thieu_index() {
        let list = vec![msg("42", "c42", &[("/-heart", &["u1"])])];
        assert_eq!(my_reaction(&list, 0, ""), None);
        assert_eq!(my_reaction(&list, 7, "u1"), None);
        assert_eq!(my_reaction(&list, 0, "u9"), None);
    }

    // -- thread gate -------------------------------------------------------------

    #[test]
    fn thread_khong_active_khong_dong() {
        let mut list = vec![msg("42", "c42", &[])];
        let before = list.clone();
        let ev = ReactionEvent {
            thread_id: "t2",
            msg_id: "42",
            icon: "/-heart",
            uid: "u1",
            removed: false,
        };
        assert!(!apply_reaction_active(Some("t1"), &mut list, &ev));
        assert!(!apply_reaction_active(None, &mut list, &ev));
        assert_eq!(list, before);
        // Đúng thread thì áp dụng.
        assert!(apply_reaction_active(Some("t2"), &mut list, &ev));
        assert!(group(&list[0], "/-heart").is_some());
    }

    // -- both ids required ---------------------------------------------------------

    #[test]
    fn event_thieu_msg_id_hoac_uid_la_noop() {
        let mut list = vec![msg("42", "c42", &[])];
        assert!(!apply_reaction_event(&mut list, "t1", "", "/-heart", "u1", false));
        assert!(!apply_reaction_event(&mut list, "t1", "42", "/-heart", "", false));
        assert!(!apply_reaction_event(&mut list, "", "42", "/-heart", "u1", false));
        assert!(list[0].reactions.is_empty());
    }

    #[test]
    fn can_send_yeu_cau_ca_msg_id_va_cli_id() {
        // Bug cũ dùng `&&`: lọt thoi một id → zalo-app trả lỗi
        // "thiếu tham số cliMsgId". Guard mới là AND đủ hai vế.
        assert!(!can_send_reaction(&msg("", "", &[])));
        assert!(!can_send_reaction(&msg("42", "", &[])));
        assert!(!can_send_reaction(&msg("", "c42", &[])));
        assert!(can_send_reaction(&msg("42", "c42", &[])));    }

    // -- multi-tap spam per uid ------------------------------------------------

    #[test]
    fn spam_nhieu_luot_cung_icon_cong_don_dung() {
        let mut list = vec![msg("42", "c42", &[("/-strong", &["u1", "u1"])])];
        apply_reaction_event(&mut list, "t1", "42", "/-strong", "u1", false);
        let g = group(&list[0], "/-strong").unwrap();
        assert_eq!(g.uids.len(), 3);
        assert_eq!(g.count, 3);
    }

    #[test]
    fn tha_tim_lien_tiep_tang_dem_den_khi_go() {
        let mut list = vec![msg("42", "c42", &[])];
        apply_reaction_event(&mut list, "t1", "42", HEART, "u1", false);
        apply_reaction_event(&mut list, "t1", "42", HEART, "u1", false);
        apply_reaction_event(&mut list, "t1", "42", HEART, "u1", false);
        assert_eq!(group(&list[0], HEART).unwrap().count, 3);
        assert_eq!(reaction_total(&list[0]), 3);
        // Gỡ cảm xúc xoá toàn bộ 3 lượt của u1.
        apply_reaction_event(&mut list, "t1", "42", "", "u1", true);
        assert!(list[0].reactions.is_empty());
    }

    #[test]
    fn tin_khac_khong_bien_doi() {
        let mut list = vec![
            msg("42", "c42", &[("/-heart", &["u1"])]),
            msg("43", "c43", &[("/-heart", &["u2"])]),
        ];
        let before_other = list[1].clone();
        assert!(apply_reaction_event(&mut list, "t1", "42", "", "u1", true));
        assert_eq!(list[1], before_other);
        assert!(list[0].reactions.is_empty());
    }

    // -- event payload ---------------------------------------------------------

    #[test]
    fn from_value_doc_chat_event_reaction() {
        let v = serde_json::json!({
            "type": "reaction", "thread_id": "t1", "msg_id": "42",
            "icon": "/-heart", "uid": "u9", "removed": false,
        });
        let ev = ReactionEvent::from_value(&v).unwrap();
        assert_eq!(ev.thread_id, "t1");
        assert_eq!(ev.msg_id, "42");
        assert_eq!(ev.icon, "/-heart");
        assert_eq!(ev.uid, "u9");
        assert!(!ev.removed);

        // Thiếu `removed` → suy từ icon rỗng (live.rs phát cả hai dạng).
        let v2 = serde_json::json!({
            "type": "reaction", "thread_id": "t1", "msg_id": "42",
            "icon": "", "uid": "u9",
        });
        assert!(ReactionEvent::from_value(&v2).unwrap().removed);

        let v3 = serde_json::json!({"type": "delete"});
        assert!(ReactionEvent::from_value(&v3).is_none());
    }

    // -- users string ----------------------------------------------------------

    #[test]
    fn rebuild_dinh_lai_users_count_va_sort() {
        let mut list = vec![msg_names(
            "42",
            "c42",
            &[("/-heart", &["u1", "u2"]), (":>", &["u3"])],
            &[("u1", "An"), ("u2", "Binh"), ("u3", "Chi")],
        )];
        // u3 thả thêm heart → heart count 3 đứng đầu, haha count 1 đứng sau.
        apply_reaction_event(&mut list, "t1", "42", "/-heart", "u3", false);
        let r = &list[0].reactions;
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].icon, "/-heart");
        assert_eq!(r[0].count, 3);
        assert!(r[0].users.contains("An") && r[0].users.contains("Chi"));
        assert_eq!(r[1].icon, ":>");
        assert_eq!(r[1].count, 1);
    }

    // -- people (viewer modal) -------------------------------------------------

    #[test]
    fn people_gop_ma_theo_uid_va_danh_dau_ban() {
        let m = msg_names(
            "42",
            "c42",
            &[("/-heart", &["me", "me", "u1"]), (":>", &["me"])],
            &[("u1", "Huỳnh"), ("me", "Tôi")],
        );
        let people = reaction_people(&m, "me", "Bạn thân", false);
        assert_eq!(people.len(), 2);
        // me có 3 lượt (2 heart + 1 haha) → đứng đầu, tên gắn "(Bạn)".
        assert_eq!(people[0].uid, "me");
        assert_eq!(people[0].name, "Tôi (Bạn)");
        assert_eq!(people[0].total, 3);
        assert_eq!(people[0].codes, vec!["/-heart".to_string(), ":>".to_string()]);
        assert_eq!(people[1].name, "Huỳnh");
        assert_eq!(reaction_total(&m), 4, "tổng lượt thả = 3 heart + 1 haha");
        assert_eq!(reaction_preview(&m, 1), vec!["/-heart".to_string()]);
    }

    #[test]
    fn people_thieu_ten_fallback_theo_quy_tac_tham_chieu() {
        // 1-1: thiếu tên → tên hội thoại.
        let m = msg("42", "c42", &[("/-heart", &["u5"])]);
        let people = reaction_people(&m, "me", "Lan", false);
        assert_eq!(people[0].name, "Lan");
        // Nhóm: thiếu tên → uid rút gọn.
        let people = reaction_people(&m, "me", "Lan", true);
        assert_eq!(people[0].name, "u5");
        // uid dài >8 ký tự → 6 ký tự + "…".
        let m2 = msg("42", "c42", &[("/-heart", &["1234567890123"])]);
        let people = reaction_people(&m2, "me", "", true);
        assert_eq!(people[0].name, "123456…");
        // uid ngắn giữ nguyên.
        assert_eq!(short_uid("u5"), "u5");
        assert_eq!(short_uid(""), "?");
    }

    #[test]
    fn self_uid_khong_ten_van_hien_ban() {
        let m = msg("42", "c42", &[("/-heart", &["me"])]);
        let people = reaction_people(&m, "me", "", true);
        assert_eq!(people[0].name, "me (Bạn)");
    }
}
