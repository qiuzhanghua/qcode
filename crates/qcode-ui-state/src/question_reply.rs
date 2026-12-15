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
    let custom = answer.custom.as_deref().unwrap_or("").trim();
    let mut values = answer.selected.clone();
    if !custom.is_empty() {
        values.push(custom.to_string());
    }
    values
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
}
