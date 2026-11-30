//! What each adapter reports as a request's usage: the cache writes and their lifetimes,
//! cached reads, reasoning, and the prompt counted before the answer (`PromptUsage`). The
//! examples are the providers' own, from their prompt-caching guides.

mod usage {
    use low_providers::anthropic::AnthropicStream;
    use low_providers::mock::{MockProvider, MockReply};
    use low_providers::openai_chat::ChatStreamState;
    use low_providers::responses::ResponsesStream;
    use low_providers::{CancellationToken, ChatRequest, Provider};
    use low_types::{Message, ProviderKind, StreamEvent, Usage};
    use serde_json::{Value, json};

    fn finished(events: &[StreamEvent]) -> Usage {
        events
            .iter()
            .find_map(|e| match e {
                StreamEvent::Finished { usage, .. } => Some(usage.clone()),
                _ => None,
            })
            .expect("the stream finished")
    }

    fn anthropic(events: &[Value]) -> Vec<StreamEvent> {
        let mut st = AnthropicStream::new("claude-opus-5-5");
        let mut out = Vec::new();
        for e in events {
            st.on_event(e, &mut out).unwrap();
        }
        st.finish(&mut out);
        out
    }

    /// The guide's "1-hour cache duration" example: 248 written, 100 of them for an hour.
    fn anthropic_usage() -> Value {
        json!({
            "input_tokens": 2048,
            "cache_read_input_tokens": 1800,
            "cache_creation_input_tokens": 248,
            "output_tokens": 1,
            "cache_creation": {"ephemeral_5m_input_tokens": 148, "ephemeral_1h_input_tokens": 100}
        })
    }

    #[test]
    fn anthropic_splits_the_cache_writes_by_lifetime() {
        let ev = anthropic(&[
            json!({"type": "message_start", "message": {"model": "claude-opus-5-5", "usage": anthropic_usage()}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": "ok"}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 503}}),
        ]);
        let u = finished(&ev);
        assert_eq!(
            u,
            Usage {
                web_searches: 0,
                cache_write_reported: None,
                input: 2048,
                cache_read: 1800,
                cache_write: 248,
                output: 503,
                reasoning: None,
                cache_write_long: Some(100),
            }
        );
        assert_eq!(u.prompt_total(), 2048 + 1800 + 248);
    }

    #[test]
    fn anthropic_without_one_hour_writes_reports_no_long_part() {
        let ev = anthropic(&[
            json!({"type": "message_start", "message": {"model": "claude-opus-5-5", "usage": {
                "input_tokens": 10, "cache_creation_input_tokens": 90, "output_tokens": 1,
                "cache_creation": {"ephemeral_5m_input_tokens": 90, "ephemeral_1h_input_tokens": 0}
            }}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 3}}),
        ]);
        let u = finished(&ev);
        assert_eq!((u.cache_write, u.cache_write_long), (90, None));
    }

    #[test]
    fn anthropic_tells_the_prompt_usage_at_message_start() {
        let ev = anthropic(&[
            json!({"type": "message_start", "message": {"model": "claude-opus-5-5", "usage": anthropic_usage()}}),
        ]);
        assert!(matches!(&ev[0], StreamEvent::Started { model, .. } if model == "claude-opus-5-5"));
        let StreamEvent::PromptUsage { usage } = &ev[1] else {
            panic!("no prompt usage after the start: {ev:?}");
        };
        assert_eq!(usage.input, 2048);
        assert_eq!(usage.cache_write_long, Some(100));
        // Only the start says it; the end says the whole.
        let n = ev
            .iter()
            .filter(|e| matches!(e, StreamEvent::PromptUsage { .. }))
            .count();
        assert_eq!(n, 1);
    }

    fn responses(usage: Value) -> Usage {
        let mut st = ResponsesStream::new("gpt-6.2-sol");
        let mut out = Vec::new();
        let done = st
            .on_event(
                &json!({"type": "response.completed", "response": {"status": "completed", "usage": usage}}),
                &mut out,
            )
            .unwrap();
        assert!(done);
        finished(&out)
    }

    #[test]
    fn responses_counts_cache_writes_apart_from_fresh_input() {
        // The guide's walkthrough, request 2: 15000 in, 12000 read, 3000 written, 0 fresh.
        let u = responses(json!({
            "input_tokens": 15000,
            "input_tokens_details": {"cached_tokens": 12000, "cache_write_tokens": 3000},
            "output_tokens": 20,
        }));
        assert_eq!(
            (u.input, u.cache_read, u.cache_write, u.cache_write_long),
            (0, 12000, 3000, None)
        );
        assert_eq!(u.prompt_total(), 15000);
    }

    #[test]
    fn responses_reads_the_twelve_hour_writes() {
        // "1,000 input tokens are ordinary input: 12000 - 4000 - 7000."
        let u = responses(json!({
            "input_tokens": 12000,
            "input_tokens_details": {
                "cached_tokens": 4000,
                "cache_write_tokens": 7000,
                "cache_write_tokens_details": {"ttl_30m_tokens": 3000, "ttl_12h_tokens": 4000}
            },
            "output_tokens": 50,
            "output_tokens_details": {"reasoning_tokens": 30}
        }));
        assert_eq!(
            u,
            Usage {
                web_searches: 0,
                // The count is there: reported (L-03).
                cache_write_reported: Some(true),
                input: 1000,
                cache_read: 4000,
                cache_write: 7000,
                output: 50,
                reasoning: Some(30),
                cache_write_long: Some(4000),
            }
        );
    }

    #[test]
    fn responses_cached_reads_and_reasoning_are_unchanged() {
        let u = responses(json!({
            "input_tokens": 2000,
            "input_tokens_details": {"cached_tokens": 1792},
            "output_tokens": 40,
            "output_tokens_details": {"reasoning_tokens": 12}
        }));
        assert_eq!(
            (u.input, u.cache_read, u.cache_write, u.reasoning),
            (208, 1792, 0, Some(12))
        );
    }

    fn chat(usage: Value) -> Usage {
        let mut st = ChatStreamState::new("gpt-6.2-sol", ProviderKind::OpenAi);
        let mut out = Vec::new();
        for c in [
            json!({"choices": [{"delta": {"content": "ok"}, "finish_reason": "stop"}]}),
            json!({"choices": [], "usage": usage}),
        ] {
            st.on_chunk(&c, &mut out);
        }
        st.finish(&mut out);
        finished(&out)
    }

    #[test]
    fn chat_counts_cache_writes_with_no_lifetime_split() {
        let u = chat(json!({
            "prompt_tokens": 15000,
            "completion_tokens": 5,
            "prompt_tokens_details": {"cached_tokens": 12000, "cache_write_tokens": 3000}
        }));
        assert_eq!(
            (u.input, u.cache_read, u.cache_write, u.cache_write_long),
            (0, 12000, 3000, None)
        );
    }

    #[test]
    fn chat_cached_reads_and_reasoning_are_unchanged() {
        let u = chat(json!({
            "prompt_tokens": 2000,
            "completion_tokens": 40,
            "prompt_tokens_details": {"cached_tokens": 1792},
            "completion_tokens_details": {"reasoning_tokens": 12}
        }));
        assert_eq!(
            (u.input, u.cache_read, u.cache_write, u.reasoning, u.output),
            (208, 1792, 0, Some(12), 40)
        );
    }

    #[tokio::test]
    async fn the_mock_reports_scripted_usage_in_order_then_its_rough_count() {
        let written = Usage {
            input: 5,
            cache_write: 100,
            cache_write_long: Some(40),
            output: 2,
            ..Default::default()
        };
        let mock = MockProvider::new([MockReply::text("one"), MockReply::text("two")])
            .with_usage([written.clone()]);
        let ask = || ChatRequest::simple("mock-model", vec![Message::user_text("hello")]);
        let s = mock.stream(ask(), CancellationToken::new()).await.unwrap();
        let events: Vec<StreamEvent> = futures_util::StreamExt::collect::<Vec<_>>(s)
            .await
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert_eq!(finished(&events), written);
        let s = mock.stream(ask(), CancellationToken::new()).await.unwrap();
        let events: Vec<StreamEvent> = futures_util::StreamExt::collect::<Vec<_>>(s)
            .await
            .into_iter()
            .map(Result::unwrap)
            .collect();
        let rough = finished(&events);
        assert!(rough.input > 0 && rough.cache_write == 0);
    }
}
