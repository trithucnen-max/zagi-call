//! Vietnamese prompt templates and structured output types for Zagi Call AI digests.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CommitmentItem {
    #[serde(default)]
    pub who: String,
    #[serde(default)]
    pub what: String,
    #[serde(default)]
    pub due: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ThreadDigest {
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub key_points: Vec<String>,
    #[serde(default)]
    pub decisions: Vec<String>,
    #[serde(default)]
    pub commitments: Vec<CommitmentItem>,
    #[serde(default)]
    pub open_questions: Vec<String>,
    #[serde(default)]
    pub mentions_me: Vec<String>,
    #[serde(default)]
    pub needs_reply: bool,
    #[serde(default)]
    pub urgency: String,
    #[serde(default)]
    pub coverage_note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PeriodThreadHighlight {
    #[serde(default)]
    pub thread_id: String,
    #[serde(default)]
    pub thread_name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub needs_reply: bool,
    #[serde(default)]
    pub urgency: String,
    #[serde(default)]
    pub commitments: Vec<CommitmentItem>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PeriodDigest {
    #[serde(default)]
    pub overview: String,
    #[serde(default)]
    pub highlights: Vec<PeriodThreadHighlight>,
    #[serde(default)]
    pub priority_replies: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PersonProfile {
    #[serde(default)]
    pub relationship_summary: String,
    #[serde(default)]
    pub topics: Vec<String>,
    #[serde(default)]
    pub open_commitments: Vec<CommitmentItem>,
    #[serde(default)]
    pub relationship_tone: String,
    #[serde(default)]
    pub suggested_followup: String,
}

pub const THREAD_DIGEST_SYSTEM: &str = "\
Bạn là trợ lý quản lý quan hệ và nhóm trên Zagi Call. \
Hãy tổng hợp lịch sử tin nhắn sau bằng tiếng Việt tự nhiên, súc tích, trung thực, không bịa đặt thông tin không có trong đoạn chat. \
Giữ nguyên các mã che thông tin nhạy cảm dạng [PHONE_1], [EMAIL_1], [BANK_1], [OTP_1] nếu xuất hiện. \
CHỈ trả về một đối tượng JSON hợp lệ theo đúng cấu trúc:\n\
{\n\
  \"summary\": \"Tóm tắt 2-4 câu ngắn gọn\",\n\
  \"key_points\": [\"Điểm chính 1\"],\n\
  \"decisions\": [\"Quyết định đã chốt\"],\n\
  \"commitments\": [{\"who\": \"Ai\", \"what\": \"Việc cam kết\", \"due\": \"Thời hạn hoặc null\"}],\n\
  \"open_questions\": [\"Câu hỏi chưa được trả lời\"],\n\
  \"mentions_me\": [\"Nội dung nhắc đến Tôi\"],\n\
  \"needs_reply\": true,\n\
  \"urgency\": \"low|medium|high\"\n\
}";

pub const THREAD_REDUCE_SYSTEM: &str = "\
Bạn nhận được nhiều bản tóm tắt JSON của các phần liên tiếp trong cùng một hội thoại Zalo. \
Hãy hợp nhất chúng thành MỘT đối tượng JSON duy nhất cùng cấu trúc (`summary`, `key_points`, `decisions`, `commitments`, `open_questions`, `mentions_me`, `needs_reply`, `urgency`), loại bỏ trùng lặp và giữ nguyên thông tin quan trọng nhất. CHỈ trả về JSON hợp lệ.";

pub const PERSON_PROFILE_SYSTEM: &str = "\
Bạn là trợ lý quản lý quan hệ cá nhân trên Zagi Call. \
Dựa trên các tin nhắn gần đây giữa Tôi và một người liên hệ (bao gồm cả chat 1:1 và các nhóm chung), \
hãy tổng hợp hồ sơ quan hệ bằng tiếng Việt súc tích, không phán xét chủ quan. \
CHỈ trả về một đối tượng JSON hợp lệ:\n\
{\n\
  \"relationship_summary\": \"Tóm tắt bối cảnh tương tác gần đây\",\n\
  \"topics\": [\"Chủ đề trao đổi chính\"],\n\
  \"open_commitments\": [{\"who\": \"Ai\", \"what\": \"Việc đang mở\", \"due\": \"Thời hạn hoặc null\"}],\n\
  \"relationship_tone\": \"Thân thiện / Công việc / Cần chú ý...\",\n\
  \"suggested_followup\": \"Gợi ý 1 bước chăm sóc hoặc phản hồi tiếp theo\"\n\
}";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AskAnswer {
    #[serde(default)]
    pub answer: String,
    #[serde(default)]
    pub key_points: Vec<String>,
}

pub const ASK_THREAD_SYSTEM: &str = "\
Bạn là trợ lý hỏi đáp thông minh của Zagi Call. \
Dựa trên bản tóm tắt và các tin nhắn gần đây của hội thoại Zalo dưới đây, hãy trả lời câu hỏi của người dùng bằng tiếng Việt rõ ràng, chính xác, đi thẳng vào trọng tâm. \
Không bịa đặt thông tin không có trong dữ liệu. \
CHỈ trả về một đối tượng JSON hợp lệ:\n\
{\n\
  \"answer\": \"Câu trả lời chi tiết, súc tích bằng tiếng Việt\",\n\
  \"key_points\": [\"Ý chính ngắn gọn (nếu có)\"]\n\
}";

pub fn thread_digest_schema_json() -> &'static str {
    r#"{"type":"object","required":["summary","key_points","decisions","commitments","open_questions","mentions_me","needs_reply","urgency"]}"#
}
