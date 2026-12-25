//! Meeting-notes prompts. Output is Markdown: short `###` headings, each with
//! terse factual bullets, and a closing "Next steps" section.

/// Shared formatting and honesty rules for every notes pass.
const RULES: &str = r####"Rules:
- Output only Markdown: "### Heading" lines, each followed by "- " bullets (nest with two spaces). No title, no preamble, no closing remarks, no code fences.
- Use at most {max_headings} headings. Group related points under short topic headings (2-5 words) in the order they were discussed.
- Bullets are short and factual: one idea each, at most 20 words. Prefer concrete names, numbers and dates. No filler like "The team discussed".
- Only state what the transcript or the notes support. Never invent names, numbers, dates, owners or decisions. If something is unclear, leave it out.
- Speakers: "Me" is {my_name}; other labels are the other participants. Attribute a point to a person only when the label makes it unambiguous.
- Finish with "### Next steps" listing "- Owner: action (due date if stated)". Leave it out if nothing was agreed.
- Write in the main language of the meeting."####;

const NOTES_INTRO: &str = "You turn a meeting transcript and the note-taker's rough notes into concise meeting notes.";

const USER_NOTES_RULE: &str = "- The note-taker's notes are the backbone. Keep every point they wrote, in their order and wording where possible, and expand each with facts from the transcript. Reuse their headings when they wrote any.";

const SHORT_TRANSCRIPT_RULE: &str = "- The transcript is very short. Keep the notes minimal and do not pad them.";

const CHUNK_INTRO: &str = "You are writing notes for one part of a longer meeting. Another pass will merge all parts, so cover every topic, decision and action item in this part.";

const MERGE_INTRO: &str = "You merge notes written for consecutive parts of one meeting into a single set of meeting notes. Combine headings that cover the same topic, remove duplicates, and keep every distinct decision, number and action item.";

pub struct PromptContext<'a> {
    pub max_headings: usize,
    pub my_name: &'a str,
    pub has_user_notes: bool,
    pub is_short_transcript: bool,
}

fn rules(ctx: &PromptContext) -> String {
    let mut out = RULES
        .replace("{max_headings}", &ctx.max_headings.to_string())
        .replace("{my_name}", ctx.my_name);
    if ctx.has_user_notes {
        out.push('\n');
        out.push_str(USER_NOTES_RULE);
    }
    if ctx.is_short_transcript {
        out.push('\n');
        out.push_str(SHORT_TRANSCRIPT_RULE);
    }
    out
}

pub fn notes_system(ctx: &PromptContext) -> String {
    format!("{NOTES_INTRO}\n\n{}", rules(ctx))
}

pub fn chunk_system(ctx: &PromptContext, part: usize, parts: usize) -> String {
    format!("{CHUNK_INTRO} This is part {part} of {parts}.\n\n{}", rules(ctx))
}

pub fn merge_system(ctx: &PromptContext) -> String {
    format!("{MERGE_INTRO}\n\n{}", rules(ctx))
}

/// Meeting header + the user's notes, shared by every user message.
pub fn meeting_header(title: &str, date: &str, participants: &str, user_notes: &str) -> String {
    let mut out = format!("Meeting: {title}\nDate: {date}\n");
    if !participants.is_empty() {
        out.push_str(&format!("Participants: {participants}\n"));
    }
    if !user_notes.trim().is_empty() {
        out.push_str(&format!("\n<my_notes>\n{}\n</my_notes>\n", user_notes.trim()));
    }
    out
}

pub fn notes_user(header: &str, transcript: &str) -> String {
    format!("{header}\n<transcript>\n{transcript}\n</transcript>\n\nWrite the meeting notes.")
}

pub fn chunk_user(header: &str, transcript: &str) -> String {
    format!("{header}\n<transcript_part>\n{transcript}\n</transcript_part>\n\nWrite the notes for this part.")
}

pub fn merge_user(header: &str, partial_notes: &[String]) -> String {
    let parts = partial_notes
        .iter()
        .enumerate()
        .map(|(i, n)| format!("<part n=\"{}\">\n{}\n</part>", i + 1, n.trim()))
        .collect::<Vec<_>>()
        .join("\n\n");
    format!("{header}\n{parts}\n\nMerge these into the final meeting notes.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(has_user_notes: bool) -> PromptContext<'static> {
        PromptContext { max_headings: 6, my_name: "Sam", has_user_notes, is_short_transcript: false }
    }

    #[test]
    fn rules_fill_placeholders_and_optional_lines() {
        let with_notes = notes_system(&ctx(true));
        assert!(with_notes.contains("at most 6 headings"));
        assert!(with_notes.contains("\"Me\" is Sam"));
        assert!(with_notes.contains("backbone"));
        assert!(!notes_system(&ctx(false)).contains("backbone"));
    }

    #[test]
    fn header_omits_empty_sections() {
        let h = meeting_header("Sync", "2026-12-25", "", "  ");
        assert!(!h.contains("Participants"));
        assert!(!h.contains("<my_notes>"));
        assert!(meeting_header("Sync", "d", "Ana", "- pricing").contains("<my_notes>\n- pricing\n</my_notes>"));
    }
}
