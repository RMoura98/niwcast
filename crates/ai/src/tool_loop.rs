//! Lets a provider call tools: runs the calls and asks again until the model stops or a limit ends it.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Tools/Service/AIToolLoopProvider.swift
use crate::types::*;

const MAX_RESULT: usize = 32_768;
/// Tool results are not trimmed like chat history is, so one turn has its own ceiling.
pub const MAX_TURN_RESULTS: usize = 131_072;
const MAX_TURN_HISTORY: usize = 1_048_576;

pub type Invoke<'a> = dyn Fn(&ToolCall, &Cancel) -> ToolResult + Send + Sync + 'a;

/// `rounds` is `None` for no limit.
pub fn stream(
    base: &dyn Provider,
    request: &Request,
    rounds: Option<u32>,
    invoke: &Invoke,
    cancel: &Cancel,
    on: &mut dyn FnMut(Event),
) -> Result<(), String> {
    let mut request = request.clone();
    let (mut spent, mut carried, mut round) = (0, 0, 0);
    while carried < MAX_TURN_HISTORY && rounds.is_none_or(|max| round < max) {
        round += 1;
        let mut answer = Message::new(Role::Assistant, "");
        base.stream(&request, cancel, &mut |event| match event {
            Event::Text(t) => {
                answer.text.push_str(&t);
                on(Event::Text(t));
            }
            Event::ToolCallRequested(c) => answer.tool_calls.push(c),
            Event::ResponseOutput(items) => answer.response_items = items,
            Event::Finished => {}
            other => on(other),
        })?;
        cancel.check()?;
        if answer.tool_calls.is_empty() {
            on(Event::Finished);
            return Ok(());
        }
        carried += if answer.response_items.is_empty() {
            answer.text.len() + answer.tool_calls.iter().map(|c| c.arguments.len()).sum::<usize>()
        } else {
            answer.response_items.iter().map(|i| i.to_string().len()).sum()
        };
        let calls = answer.tool_calls.clone();
        request.messages.push(answer);
        for call in calls {
            cancel.check()?;
            let tool = request.tools.iter().find(|t| t.name == call.name);
            on(Event::ToolCall {
                id: call.id.clone(),
                origin: tool.map_or(String::new(), |t| t.origin.clone()),
                title: tool.map_or(call.name.clone(), |t| t.title.clone()),
            });
            let result = bounded(invoke(&call, cancel), &mut spent);
            cancel.check()?;
            on(Event::ToolResult { id: call.id, is_error: result.is_error });
            carried += result.content.len();
            request.messages.push(Message { tool_result: Some(result), ..Message::new(Role::Tool, "") });
        }
    }
    Err(if carried >= MAX_TURN_HISTORY {
        "Stopped because this turn's tool history is too large.".into()
    } else {
        format!("Stopped after {round} rounds of tool calls.")
    })
}

pub fn bounded(mut result: ToolResult, spent: &mut usize) -> ToolResult {
    if *spent >= MAX_TURN_RESULTS {
        return ToolResult::failure(&result.call_id, "This turn's tool output budget is used up.");
    }
    let allowed = MAX_RESULT.min(MAX_TURN_RESULTS - *spent);
    *spent += result.content.len().min(allowed);
    if result.content.len() > allowed {
        result.content = format!("{}\n…truncated.", clip_bytes(&result.content, allowed));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Calls a tool every round until `stop_after`.
    struct Caller(AtomicUsize, usize);
    impl Provider for Caller {
        fn stream(&self, r: &Request, _: &Cancel, on: &mut dyn FnMut(Event)) -> Result<(), String> {
            let n = self.0.fetch_add(1, Ordering::SeqCst);
            assert_eq!(r.messages.len(), 1 + n * 2, "each round replays the call and its result");
            on(Event::Text(format!("{n}.")));
            if n < self.1 {
                on(Event::ToolCallRequested(ToolCall { id: n.to_string(), name: "t".into(), ..Default::default() }));
            }
            on(Event::Finished);
            Ok(())
        }
    }

    fn run(stop_after: usize, rounds: Option<u32>) -> (Vec<Event>, Result<(), String>) {
        let mut events = vec![];
        let request = Request::new(None, vec![Message::new(Role::User, "go")]);
        let invoke = |c: &ToolCall, _: &Cancel| ToolResult { call_id: c.id.clone(), content: "ok".into(), is_error: false };
        let done = stream(&Caller(AtomicUsize::new(0), stop_after), &request, rounds, &invoke, &Cancel::default(), &mut |e| events.push(e));
        (events, done)
    }

    #[test]
    fn stops_when_the_model_does_or_at_the_limit() {
        let (events, done) = run(2, Some(10));
        assert!(done.is_ok());
        assert_eq!(events.iter().filter(|e| **e == Event::Finished).count(), 1);
        assert_eq!(events.iter().filter(|e| matches!(e, Event::ToolResult { .. })).count(), 2);
        assert_eq!(run(99, Some(3)).1.unwrap_err(), "Stopped after 3 rounds of tool calls.");
    }

    #[test]
    fn results_are_cut_between_characters() {
        let mut spent = 0;
        let big = |n| ToolResult { call_id: "1".into(), content: "é".repeat(n), is_error: false };
        assert!(bounded(big(20_000), &mut spent).content.ends_with("…truncated."));
        for _ in 0..3 {
            bounded(big(20_000), &mut spent);
        }
        assert!(bounded(big(1), &mut spent).is_error);
    }
}
