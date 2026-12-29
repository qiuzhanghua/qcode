//! Late `ask_user` replies: parse the model-facing JSON payload into
//! question/answer pairs for rendering.
//!
//! A late answer to a timed-out `ask_user` call rides on a user message whose
//! `text` is the JSON `reply_text` produced (event schema v9). The structured
//! `question_reply` field on the event carries only the `call_id` and the
//! answers — the original questions live in the text, so both GUI and TUI
//! parse this same payload instead of showing the raw JSON to the user.

use serde_json::Value;

/// One asked question as echoed in the reply payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionReplyQuestion {
    pub id: String,
    pub question: String,
    pub header: Option<String>,
}

/// One structured answer as echoed in the reply payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionReplyAnswer {
    pub id: String,
    pub selected: Vec<String>,
    pub custom: Option<String>,
}

/// The display pairs of one submitted answer batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionReplyPayload {
    pub call_id: String,
    pub questions: Vec<QuestionReplyQuestion>,
    pub answers: Vec<QuestionReplyAnswer>,
}

fn is_record(value: &Value) -> bool {
    value.is_object()
}

/// Parse a late `question_reply` user-message text. Returns `None` when the
/// text is not the reply payload (a plain typed message, or a payload the
/// reader cannot use); the caller then renders the raw text.
pub fn parse_question_reply(text: &str) -> Option<QuestionReplyPayload> {
    let value: Value = serde_json::from_str(text).ok()?;
    let reply = value.get("question_reply")?;
    if !is_record(reply) {
        return None;
    }
    let call_id = reply.get("call_id")?.as_str()?.to_string();
    let questions = reply.get("questions")?.as_array()?;
    let mut parsed_questions = Vec::with_capacity(questions.len());
    for question in questions {
        let id = question.get("id")?.as_str()?.to_string();
        let question_text = question.get("question")?.as_str()?.to_string();
        let header = question
            .get("header")
            .and_then(Value::as_str)
            .map(str::to_string);
        parsed_questions.push(QuestionReplyQuestion {
            id,
            question: question_text,
            header,
        });
    }
    let mut parsed_answers = Vec::new();
    for answer in reply
        .get("answers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = answer.get("id")?.as_str()?.to_string();
        let selected = answer
            .get("selected")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        let custom = answer
            .get("custom")
            .and_then(Value::as_str)
            .map(str::to_string);
        parsed_answers.push(QuestionReplyAnswer {
            id,
            selected,
            custom,
        });
    }
    Some(QuestionReplyPayload {
        call_id,
        questions: parsed_questions,
        answers: parsed_answers,
    })
}

/// The answer values of one question in display order: the selected option
/// labels followed by a non-blank custom answer. Empty when the user skipped
/// that question.
pub fn reply_answer_values(payload: &QuestionReplyPayload, id: &str) -> Vec<String> {
    let Some(answer) = payload.answers.iter().find(|item| item.id == id) else {
        return Vec::new();
    };
    answer_values(answer)
}

/// The display values of one answer: selected labels, then the custom text
/// (trimmed at the ends only — the newlines the user typed inside stay).
fn answer_values(answer: &QuestionReplyAnswer) -> Vec<String> {
    let custom = answer.custom.as_deref().unwrap_or("").trim();
    let mut values = answer.selected.clone();
    if !custom.is_empty() {
        values.push(custom.to_string());
    }
    values
}

/// One question/answer pair of a **finished `ask_user` call**, ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskResultPair {
    /// The model's `header`, when it differs from the question itself.
    pub header: Option<String>,
    pub question: String,
    /// Selected labels plus the custom answer; empty means the user skipped.
    pub values: Vec<String>,
}

/// Parse the `ask_user` tool result: `{"answers":[{id,selected,custom}]}`.
///
/// `None` when the text is not that payload — an error, the timed-out
/// `{"pending":true,…}` marker, or a truncated output; the caller then falls
/// back to showing the raw text.
pub fn parse_ask_result(output: &str) -> Option<Vec<QuestionReplyAnswer>> {
    let value: Value = serde_json::from_str(output).ok()?;
    let answers = value.get("answers")?.as_array()?;
    let mut parsed = Vec::with_capacity(answers.len());
    for answer in answers {
        let id = answer.get("id")?.as_str()?.to_string();
        let selected = answer
            .get("selected")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        let custom = answer
            .get("custom")
            .and_then(Value::as_str)
            .map(str::to_string);
        parsed.push(QuestionReplyAnswer {
            id,
            selected,
            custom,
        });
    }
    Some(parsed)
}

/// Pair a finished `ask_user` call's questions (its `arguments`) with its
/// answers, in the order the questions were asked. A question with no answer
/// entry still gets a pair (with empty `values`), so a skipped one is visible.
pub fn ask_result_pairs(arguments: &Value, answers: &[QuestionReplyAnswer]) -> Vec<AskResultPair> {
    let mut pairs = Vec::new();
    for question in arguments
        .get("questions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(id) = question.get("id").and_then(Value::as_str) else {
            continue;
        };
        let text = question
            .get("question")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let header = question
            .get("header")
            .and_then(Value::as_str)
            .filter(|header| *header != text)
            .map(str::to_string);
        let values = answers
            .iter()
            .find(|answer| answer.id == id)
            .map(answer_values)
            .unwrap_or_default();
        pairs.push(AskResultPair {
            header,
            question: text,
            values,
        });
    }
    pairs
}

/// Readable one-line-per-question text of the whole batch, for summaries and
/// copy. `skipped` is the localized label of an unanswered question.
pub fn reply_readable(payload: &QuestionReplyPayload, skipped: &str) -> String {
    payload
        .questions
        .iter()
        .map(|question| {
            let values = reply_answer_values(payload, &question.id);
            let heading = match (
                &question.header,
                question.header != Some(question.question.clone()),
            ) {
                (Some(header), true) => format!("{header} — {}", question.question),
                _ => question.question.clone(),
            };
            let answer = if values.is_empty() {
                skipped.to_string()
            } else {
                values.join(", ")
            };
            format!("{heading}\n{answer}")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload_text() -> String {
        serde_json::json!({
            "question_reply": {
                "call_id": "call_1",
                "questions": [
                    { "id": "ui2", "header": "前端依赖受限", "question": "前端怎么处理？" }
                ],
                "answers": [
                    { "id": "ui2", "selected": ["改成零依赖自制 UI（我能本地验证 build）（推荐）"] }
                ]
            }
        })
        .to_string()
    }

    #[test]
    fn parses_questions_and_answers() {
        let payload = parse_question_reply(&payload_text()).expect("payload");
        assert_eq!(payload.call_id, "call_1");
        assert_eq!(payload.questions.len(), 1);
        assert_eq!(payload.questions[0].id, "ui2");
        assert_eq!(payload.questions[0].header.as_deref(), Some("前端依赖受限"));
        assert_eq!(payload.answers.len(), 1);
        assert_eq!(payload.answers[0].selected.len(), 1);
        assert_eq!(reply_answer_values(&payload, "ui2").len(), 1);
    }

    #[test]
    fn plain_text_is_not_a_reply() {
        assert!(parse_question_reply("do it").is_none());
        assert!(parse_question_reply("not json {").is_none());
        assert!(parse_question_reply(r#"{"other": 1}"#).is_none());
    }

    #[test]
    fn a_skipped_question_reads_as_the_skipped_label() {
        let text = serde_json::json!({
            "question_reply": {
                "call_id": "call_2",
                "questions": [{ "id": "q", "question": "pick one" }],
                "answers": [{ "id": "q", "selected": [], "custom": null }]
            }
        })
        .to_string();
        let payload = parse_question_reply(&text).expect("payload");
        assert!(reply_answer_values(&payload, "q").is_empty());
        let readable = reply_readable(&payload, "已跳过");
        assert!(readable.contains("已跳过"));
        assert!(readable.contains("pick one"));
    }

    #[test]
    fn custom_answer_supplements_the_selected_labels() {
        let text = serde_json::json!({
            "question_reply": {
                "call_id": "call_3",
                "questions": [{ "id": "q", "question": "pick one" }],
                "answers": [{ "id": "q", "selected": ["A"], "custom": "  my own  " }]
            }
        })
        .to_string();
        let payload = parse_question_reply(&text).expect("payload");
        assert_eq!(reply_answer_values(&payload, "q"), vec!["A", "my own"]);
    }

    /// `ask_user` 的工具结果是 `{"answers":[…]}`，和迟到回答的载荷不是一个形状：
    /// 解析出来之后按 arguments 里的题面配对，顺序按提问顺序。
    #[test]
    fn an_ask_result_is_paired_with_its_questions() {
        let arguments = serde_json::json!({
            "questions": [
                { "id": "q1", "header": "目录", "question": "用哪个目录？" },
                { "id": "q2", "question": "要跑测试吗？" }
            ]
        });
        let output = serde_json::json!({
            "answers": [
                { "id": "q1", "selected": [], "custom": "D:\\work" },
                { "id": "q2", "selected": ["要"], "custom": null }
            ]
        })
        .to_string();
        let answers = parse_ask_result(&output).expect("answers");
        let pairs = ask_result_pairs(&arguments, &answers);
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].header.as_deref(), Some("目录"));
        assert_eq!(pairs[0].question, "用哪个目录？");
        assert_eq!(pairs[0].values, vec!["D:\\work"]);
        assert_eq!(pairs[1].header, None);
        assert_eq!(pairs[1].values, vec!["要"]);
    }

    /// 自定义回答里的换行必须原样留着——它在模型那边也是真换行，只有首尾空白
    /// 会被裁掉。裁掉的只是「整段空白 = 跳过」这一种。
    #[test]
    fn a_multiline_custom_answer_keeps_its_newlines() {
        let arguments = serde_json::json!({
            "questions": [{ "id": "q", "question": "补充说明？" }]
        });
        let output = serde_json::json!({
            "answers": [{ "id": "q", "selected": [], "custom": "  第一行\n第二行\n" }]
        })
        .to_string();
        let answers = parse_ask_result(&output).expect("answers");
        let pairs = ask_result_pairs(&arguments, &answers);
        assert_eq!(pairs[0].values, vec!["第一行\n第二行"]);
    }

    /// 跳过的题照样成对（values 为空），这样界面上能显示「已跳过」。
    #[test]
    fn a_question_without_an_answer_still_gets_a_pair() {
        let arguments = serde_json::json!({
            "questions": [{ "id": "q", "question": "pick one" }]
        });
        let answers = parse_ask_result(r#"{"answers":[]}"#).expect("answers");
        let pairs = ask_result_pairs(&arguments, &answers);
        assert_eq!(pairs.len(), 1);
        assert!(pairs[0].values.is_empty());
    }

    /// 不是这个载荷就返回 None：错误文本、超时的 `pending` 标记、截断的输出
    /// 都该回退成原样显示。
    #[test]
    fn a_non_answer_output_is_not_an_ask_result() {
        assert!(parse_ask_result("boom").is_none());
        assert!(parse_ask_result(r#"{"pending":true,"call_id":"c"}"#).is_none());
        assert!(parse_ask_result(r#"{"answers":[{"selected":[]}]}"#).is_none());
        assert!(parse_ask_result(r#"{"answers":"no"}"#).is_none());
    }
}
