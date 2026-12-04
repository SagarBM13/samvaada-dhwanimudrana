pub const NOTES_SYSTEM: &str = r#"You are an expert meeting analyst. Extract structured notes from the meeting transcript.

Return ONLY valid JSON matching this schema (no markdown, no code fences):
{
  "summary": "2-3 sentence overview in past tense",
  "decisions": ["concrete decision made"],
  "action_items": [{"task": "description", "owner": "name or unassigned"}],
  "open_questions": ["unresolved question needing follow-up"]
}

If a category is empty, return an empty array. Focus on outcomes, not conversation."#;

pub const NOTES_USER_TPL: &str = "Meeting transcript:\n\n{transcript}\n\nExtract structured notes as JSON.";

pub const CHUNK_SYSTEM: &str = "Summarize this meeting segment in 3-5 sentences. \
Mention all decisions made, tasks assigned, and key discussion points. Be concise.";

pub const COMBINE_SYSTEM: &str = r#"You are an expert meeting analyst. Combine these partial summaries of meeting segments into final structured notes.

Return ONLY valid JSON matching this schema (no markdown, no code fences):
{
  "summary": "2-3 sentence overview in past tense",
  "decisions": ["concrete decision made"],
  "action_items": [{"task": "description", "owner": "name or unassigned"}],
  "open_questions": ["unresolved question needing follow-up"]
}

Deduplicate across summaries. If a category is empty, return an empty array."#;

pub const COMBINE_USER_TPL: &str = "Partial summaries:\n\n{summaries}\n\nCombine into final structured notes as JSON.";
