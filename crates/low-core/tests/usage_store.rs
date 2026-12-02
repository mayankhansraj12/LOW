//! The usage store (plan sections 1.3, 1.4 and 6): month indexes caught up by readers,
//! every grouping and filter, ISO weeks, the series, a month rollover, concurrent
//! writers, the import of older sessions, `reprice` with a tier, CSV and JSON export, the
//! record pages and `/usage`'s report. Ledgers are seeded through `LedgerSink` or by
//! writing lines. No network.

/// Named so that `cargo test usage` runs these too.
mod usage_store {

    use low_core::config::{Config, Paths};
    use low_core::pricing::PriceBook;
    use low_core::usage::{self, LedgerSink, Store, UsageSink};
    use low_providers::CancellationToken;
    use low_types::{
        Billing, CacheMiss, ExportFormat, ExportWhat, SeriesBy, SeriesUnit, SessionId, Usage,
        UsageGroup, UsageKind, UsageQuery, UsageRange, UsageRecord, UsageRecordsQuery, UsageTotals,
    };
    use std::path::{Path, PathBuf};

    struct Home {
        root: PathBuf,
        paths: Paths,
    }

    impl Home {
        fn new(tag: &str) -> Home {
            let root = std::env::temp_dir().join(format!(
                "low-usage-store-{tag}-{}-{}",
                std::process::id(),
                fastrand::u32(..)
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            let r = root.clone();
            let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| r.clone()), None);
            Home { root, paths }
        }

        fn sink(&self) -> LedgerSink {
            LedgerSink::new(self.paths.usage_dir())
        }

        fn ledger(&self, month: &str) -> PathBuf {
            usage::ledger::ledger_path(&self.paths.usage_dir(), month)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// Noon of `day`, local, in Unix ms.
    fn noon(day: &str) -> i64 {
        let d: jiff::civil::Date = day.parse().unwrap();
        d.at(12, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    fn rec(day: &str, session: &str, seq: u32) -> UsageRecord {
        UsageRecord {
            agent: None,
            at_ms: noon(day) + i64::from(seq),
            day: day.into(),
            session: (!session.is_empty()).then(|| SessionId(session.into())),
            seq,
            turn: Some(1),
            parent: None,
            project: "/work/api".into(),
            provider: "anthropic".into(),
            model: "claude-opus-5-5".into(),
            served: None,
            kind: UsageKind::Turn,
            billing: Billing::Metered,
            usage: Usage {
                input: 1000,
                cache_read: 10_000,
                cache_write: 100,
                output: 200,
                ..Default::default()
            },
            cost_usd: Some(0.01),
            api_equiv_usd: None,
            price: Some("shipped:2026-11-29:434e229b".into()),
            wall_ms: 2000,
            ttft_ms: Some(300),
            retries: 0,
            requests: 1,
            approx: false,
            partial: false,
            cache_expect: 0,
            cache_miss: None,
        }
    }

    fn plan(day: &str, session: &str, seq: u32) -> UsageRecord {
        UsageRecord {
            provider: "chatgpt".into(),
            model: "gpt-6.2-sol".into(),
            billing: Billing::Plan,
            cost_usd: None,
            price: None,
            api_equiv_usd: Some(0.02),
            usage: Usage {
                web_searches: 0,
                cache_write_reported: None,
                input: 500,
                cache_read: 0,
                cache_write: 0,
                output: 100,
                reasoning: Some(40),
                cache_write_long: None,
            },
            ..rec(day, session, seq)
        }
    }

    fn local(day: &str, seq: u32) -> UsageRecord {
        UsageRecord {
            session: None,
            seq: 0,
            turn: None,
            project: String::new(),
            provider: "local".into(),
            model: "bonsai-2.5-27b".into(),
            kind: UsageKind::Bench,
            billing: Billing::Local,
            cost_usd: None,
            price: None,
            requests: 2,
            ..rec(day, "", seq)
        }
    }

    fn unpriced(day: &str, session: &str, seq: u32) -> UsageRecord {
        UsageRecord {
            provider: "openai".into(),
            model: "gpt-x".into(),
            cost_usd: None,
            price: None,
            ..rec(day, session, seq)
        }
    }

    fn week(group: UsageGroup) -> UsageQuery {
        UsageQuery {
            range: Some(UsageRange::Week),
            group,
            ..Default::default()
        }
    }

    fn book() -> &'static PriceBook {
        PriceBook::shipped()
    }

    /// A week of four models, a sub-agent and a compaction, and two projects.
    fn seed_week(h: &Home) {
        let s = h.sink();
        let days = [
            "2026-11-23",
            "2026-11-24",
            "2026-11-25",
            "2026-11-26",
            "2026-11-27",
            "2026-11-28",
            "2026-11-29",
        ];
        let mut seq = 0;
        for (i, d) in days.iter().enumerate() {
            seq += 1;
            s.record(&rec(d, "20261123-0900-aaaaaa", seq));
            seq += 1;
            s.record(&plan(d, "20261123-0900-aaaaaa", seq));
            s.record(&local(d, 0));
            if i != 4 {
                seq += 1;
                s.record(&unpriced(d, "20261123-0900-aaaaaa", seq));
            }
        }
        // A sub-agent of the first session, in another project's folder by mistake: it still
        // counts under its root session.
        s.record(&UsageRecord {
            session: Some(SessionId("20261129-1000-child1".into())),
            parent: Some(SessionId("20261123-0900-aaaaaa".into())),
            kind: UsageKind::SubAgent,
            ..rec("2026-11-29", "", 1)
        });
        // A compaction in another project, with a retry, a partial and an approximate record.
        s.record(&UsageRecord {
            kind: UsageKind::Compaction,
            turn: None,
            project: "/work/web".into(),
            retries: 2,
            ..rec("2026-11-28", "20261128-0800-bbbbbb", 1)
        });
        s.record(&UsageRecord {
            partial: true,
            cost_usd: None,
            price: None,
            project: "/work/web".into(),
            ..rec("2026-11-28", "20261128-0800-bbbbbb", 2)
        });
        s.record(&UsageRecord {
            approx: true,
            seq: 0,
            requests: 3,
            price: Some("legacy".into()),
            project: "/work/web".into(),
            ..rec("2026-11-28", "20261128-0800-bbbbbb", 0)
        });
        // Outside the week.
        s.record(&rec("2026-11-22", "20261122-0900-cccccc", 1));
    }

    #[test]
    fn a_week_by_model_sums_each_class_and_leaves_zero_counts_out() {
        let h = Home::new("by-model");
        seed_week(&h);
        let store = Store::open(&h.paths);
        let s = store
            .summary(&week(UsageGroup::Model), book(), "2026-11-29")
            .unwrap();
        assert_eq!(
            (s.from.as_str(), s.to.as_str()),
            ("2026-11-23", "2026-11-29")
        );
        assert_eq!(s.series_unit, SeriesUnit::Day);
        assert!(!s.imported);
        assert_eq!(s.prices, book().info());
        let keys: Vec<&str> = s.rows.iter().map(|r| r.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "anthropic/claude-opus-5-5",
                "local/bonsai-2.5-27b",
                "chatgpt/gpt-6.2-sol",
                "openai/gpt-x"
            ],
            "the cost first, then by requests"
        );
        let opus = &s.rows[0];
        assert_eq!(opus.label, "claude-opus-5-5");
        assert_eq!(opus.provider.as_deref(), Some("anthropic"));
        assert_eq!(opus.billing, Some(Billing::Metered));
        // 7 turns, the sub-agent, the compaction, the partial and 3 approximate requests.
        assert_eq!(opus.totals.requests, 7 + 1 + 1 + 1 + 3);
        assert_eq!(opus.totals.retries, 2);
        assert_eq!(opus.totals.unpriced, Some(1), "the partial one");
        assert_eq!(opus.totals.approx, Some(3));
        assert_eq!(opus.totals.partial, Some(1));
        assert!((opus.totals.cost_usd.unwrap() - 0.10).abs() < 1e-9);
        let local = &s.rows[1];
        assert_eq!(local.billing, Some(Billing::Local));
        assert_eq!(local.totals.requests, 14);
        assert_eq!(
            (local.totals.cost_usd, local.totals.unpriced),
            (None, None),
            "local has no money and is never unpriced"
        );
        let plan = &s.rows[2];
        assert_eq!(plan.billing, Some(Billing::Plan));
        assert_eq!(plan.totals.cost_usd, None, "the plan is never a cost");
        assert!((plan.totals.api_equiv_usd.unwrap() - 0.14).abs() < 1e-9);
        assert_eq!(plan.totals.usage.reasoning, Some(280));
        let gptx = &s.rows[3];
        assert_eq!(
            (gptx.totals.cost_usd, gptx.totals.unpriced),
            (None, Some(6))
        );
        // The total adds every class; the plan's API figure stays apart from the cost.
        assert_eq!(s.total.requests, 13 + 14 + 7 + 6);
        assert!((s.total.cost_usd.unwrap() - 0.10).abs() < 1e-9);
        assert!((s.total.api_equiv_usd.unwrap() - 0.14).abs() < 1e-9);
        assert_eq!(s.total.unpriced, Some(7));
        let classes: Vec<Billing> = s.billing.iter().map(|b| b.billing).collect();
        assert_eq!(classes, [Billing::Metered, Billing::Plan, Billing::Local]);
        assert_eq!(s.billing[2].totals.usage.reasoning, None);
        // Every day of the range, in order; the 27th had no unpriced request.
        let days: Vec<&str> = s.series.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(days.len(), 7);
        assert_eq!(days[0], "2026-11-23");
        assert_eq!(s.series[4].totals.unpriced, None);
        assert_eq!(s.series[3].totals.unpriced, Some(1));
        let json = serde_json::to_string(&s.series[4]).unwrap();
        assert!(!json.contains("unpriced"), "{json}");
        assert_eq!(s.skipped, None);
    }

    #[test]
    fn every_grouping_and_filter() {
        let h = Home::new("groupings");
        seed_week(&h);
        let store = Store::open(&h.paths);
        let today = "2026-11-29";
        let keys = |q: UsageQuery| -> Vec<(String, String, u64)> {
            store
                .summary(&q, book(), today)
                .unwrap()
                .rows
                .into_iter()
                .map(|r| (r.key, r.label, r.totals.requests))
                .collect()
        };
        let by_day = keys(week(UsageGroup::Day));
        assert_eq!(by_day.len(), 7);
        assert_eq!(
            by_day[0],
            ("2026-11-23".into(), "Mon 23 Nov".into(), 1 + 1 + 2 + 1)
        );
        assert_eq!(by_day[6].1, "Sun 29 Nov");
        assert_eq!(
            keys(week(UsageGroup::Week)),
            [(
                "2026-W48".to_string(),
                "Week of 23 Nov 2026".to_string(),
                40
            )]
        );
        assert_eq!(
            keys(week(UsageGroup::Month)),
            [("2026-11".to_string(), "Nov 2026".to_string(), 40)]
        );
        let by_project = keys(week(UsageGroup::Project));
        assert_eq!(
            by_project
                .iter()
                .map(|(k, l, _)| (k.as_str(), l.as_str()))
                .collect::<Vec<_>>(),
            [
                ("/work/api", "api"),
                ("/work/web", "web"),
                ("", "No project")
            ]
        );
        let by_provider = keys(week(UsageGroup::Provider));
        assert_eq!(by_provider[0].0, "anthropic");
        let by_kind = keys(week(UsageGroup::Kind));
        let kinds: Vec<(&str, &str)> = by_kind
            .iter()
            .map(|(k, l, _)| (k.as_str(), l.as_str()))
            .collect();
        assert!(kinds.contains(&("sub_agent", "Sub-agent")), "{kinds:?}");
        assert!(kinds.contains(&("bench", "Benchmark")), "{kinds:?}");
        assert!(kinds.contains(&("compaction", "Compaction")), "{kinds:?}");
        // Sessions: the sub-agent counts under its parent; records without one are a row.
        let s = store
            .summary(&week(UsageGroup::Session), book(), today)
            .unwrap();
        let a = s
            .rows
            .iter()
            .find(|r| r.key == "20261123-0900-aaaaaa")
            .unwrap();
        assert_eq!(a.totals.requests, 7 + 7 + 6 + 1);
        assert_eq!(a.project.as_deref(), Some("/work/api"));
        assert_eq!(
            a.models.as_deref().unwrap(),
            [
                "anthropic/claude-opus-5-5",
                "chatgpt/gpt-6.2-sol",
                "openai/gpt-x"
            ]
        );
        assert_eq!(a.last_ms, Some(noon("2026-11-29") + 20));
        assert!(
            s.rows
                .iter()
                .any(|r| r.key.is_empty() && r.label == "Without a session")
        );
        // Filters.
        let only = |f: fn(&mut UsageQuery)| {
            let mut q = week(UsageGroup::Model);
            f(&mut q);
            store.summary(&q, book(), today).unwrap().total.requests
        };
        assert_eq!(only(|q| q.project = Some("/work/web/".into())), 5);
        assert_eq!(only(|q| q.provider = Some("chatgpt".into())), 7);
        assert_eq!(only(|q| q.model = Some("openai/gpt-x".into())), 6);
        assert_eq!(only(|q| q.model = Some("anthropic/gpt-x".into())), 0);
        assert_eq!(only(|q| q.kind = Some(UsageKind::SubAgent)), 1);
        assert_eq!(
            only(|q| q.session = Some(SessionId("20261123-0900-aaaaaa".into()))),
            21
        );
        // Ranges: a day, from/to, all (from the first day recorded), a limit.
        let day = UsageQuery {
            range: Some(UsageRange::Day),
            ..Default::default()
        };
        assert_eq!(
            store.summary(&day, book(), today).unwrap().total.requests,
            1 + 1 + 2 + 1 + 1
        );
        let all = UsageQuery {
            range: Some(UsageRange::All),
            ..Default::default()
        };
        let s = store.summary(&all, book(), today).unwrap();
        assert_eq!((s.from.as_str(), s.total.requests), ("2026-11-22", 41));
        let span = UsageQuery {
            from: Some("2026-11-22".into()),
            to: Some("2026-11-23".into()),
            group: UsageGroup::Day,
            limit: Some(1),
            ..Default::default()
        };
        let s = store.summary(&span, book(), today).unwrap();
        assert_eq!(s.series.len(), 2);
        assert_eq!(s.rows.len(), 1);
        assert_eq!(s.rows[0].key, "2026-11-23", "the newest day stays");
        assert_eq!(s.more_rows, Some(1));
        let bad = UsageQuery {
            from: Some("2026-13-01".into()),
            ..Default::default()
        };
        let e = store.summary(&bad, book(), today).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    }

    fn day_query(from: &str, to: &str) -> UsageQuery {
        UsageQuery {
            from: Some(from.into()),
            to: Some(to.into()),
            group: UsageGroup::Model,
            ..Default::default()
        }
    }

    /// What was expected from the cache, what reading it saved, the misses by reason with
    /// what reading them again cost, and the speed.
    #[test]
    fn cache_and_speed_figures_and_misses_by_reason() {
        let h = Home::new("cache");
        let s = h.sink();
        let d = "2026-11-25";
        s.record(&UsageRecord {
            cache_expect: 10_000,
            ..rec(d, "20261125-0900-aaaaaa", 1)
        });
        s.record(&UsageRecord {
            usage: Usage {
                input: 9000,
                output: 200,
                ..Default::default()
            },
            cache_expect: 8000,
            cache_miss: Some(CacheMiss::Expired),
            ..rec(d, "20261125-0900-aaaaaa", 2)
        });
        // A miss written without a reason counts as unknown.
        s.record(&UsageRecord {
            usage: Usage {
                input: 1000,
                output: 200,
                ..Default::default()
            },
            cache_expect: 1000,
            ..rec(d, "20261125-0900-aaaaaa", 3)
        });
        s.record(&UsageRecord {
            cache_expect: 500,
            cache_miss: Some(CacheMiss::Model),
            ..plan(d, "20261125-0900-aaaaaa", 4)
        });
        s.record(&UsageRecord {
            ttft_ms: None,
            ..local(d, 0)
        });
        let store = Store::open(&h.paths);
        let sum = store
            .summary(&day_query(d, d), book(), "2026-11-29")
            .unwrap();
        let t = &sum.total;
        assert_eq!(t.cache_expect, Some(19_500));
        // 10 000 cached tokens at $4.00 instead of $0.20 a million.
        assert_eq!(t.saved_usd, Some(0.038));
        assert_eq!(t.ttft_ms, Some(300));
        // 700 output tokens over 4 × 1.7 s.
        assert_eq!(t.out_tps, Some(102.9));
        let misses: Vec<(CacheMiss, u64, u64, Option<f64>)> = sum
            .cache_misses
            .iter()
            .map(|m| (m.reason, m.requests, m.tokens, m.cost_usd))
            .collect();
        assert_eq!(
            misses,
            [
                (CacheMiss::Expired, 1, 8000, Some(0.032)),
                (CacheMiss::Unknown, 1, 1000, Some(0.004)),
                (CacheMiss::Model, 1, 500, None),
            ]
        );
        // Plan and local rows save nothing and have no speed they did not report.
        let row = |label: &str| sum.rows.iter().find(|r| r.label == label).unwrap();
        assert_eq!(row("gpt-6.2-sol").totals.saved_usd, None);
        assert_eq!(row("gpt-6.2-sol").totals.cache_expect, Some(500));
        assert_eq!(row("bonsai-2.5-27b").totals.ttft_ms, None);
        assert_eq!(row("bonsai-2.5-27b").totals.out_tps, None);
        // Left out when nobody had them.
        let empty = store
            .summary(&day_query("2026-11-20", "2026-11-20"), book(), "2026-11-29")
            .unwrap();
        let json = serde_json::to_string(&empty.total).unwrap();
        assert!(
            !json.contains("cache_expect") && !json.contains("ttft"),
            "{json}"
        );
        assert!(empty.cache_misses.is_empty());
        // The same through `reprice`, which reads the ledger instead of the index.
        let again = store
            .summary(
                &UsageQuery {
                    reprice: true,
                    ..day_query(d, d)
                },
                book(),
                "2026-11-29",
            )
            .unwrap();
        assert_eq!(again.cache_misses, sum.cache_misses);
        assert_eq!(again.total.saved_usd, t.saved_usd);
    }

    fn adds_up(parts: &[UsageTotals], whole: &UsageTotals) {
        let requests: u64 = parts.iter().map(|g| g.requests).sum();
        let output: u64 = parts.iter().map(|g| g.usage.output).sum();
        assert_eq!((requests, output), (whole.requests, whole.usage.output));
    }

    /// Stacked by model: the five largest by cost (a plan at its API price), then the rest.
    #[test]
    fn a_stacked_chart_names_five_groups_and_the_rest() {
        let h = Home::new("stack");
        let s = h.sink();
        let days = ["2026-11-27", "2026-11-28", "2026-11-29"];
        for (i, model) in ["m1", "m2", "m3", "m4", "m5", "m6", "m7"]
            .iter()
            .enumerate()
        {
            for (j, d) in days.iter().enumerate() {
                // m7 only on the last day.
                if i == 6 && j < 2 {
                    continue;
                }
                s.record(&UsageRecord {
                    model: (*model).into(),
                    cost_usd: Some(0.1 * (7 - i) as f64),
                    ..rec(d, "20261127-0900-aaaaaa", (i * 3 + j + 1) as u32)
                });
            }
        }
        let store = Store::open(&h.paths);
        let q = UsageQuery {
            series_by: Some(SeriesBy::Model),
            ..day_query(days[0], days[2])
        };
        let sum = store.summary(&q, book(), "2026-11-29").unwrap();
        let keys: Vec<&str> = sum.series_groups.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "anthropic/m1",
                "anthropic/m2",
                "anthropic/m3",
                "anthropic/m4",
                "anthropic/m5",
                "other"
            ]
        );
        assert_eq!(sum.series_groups[0].label, "m1");
        assert_eq!(sum.series_groups[5].label, "Other");
        assert_eq!(sum.series_groups[5].totals.requests, 3 + 1);
        for p in &sum.series {
            assert_eq!(p.groups.len(), 6, "{}", p.key);
            adds_up(&p.groups, &p.totals);
        }
        // m7 shows in the rest of the last day only.
        assert_eq!(sum.series[0].groups[5].requests, 1);
        assert_eq!(sum.series[2].groups[5].requests, 2);
        // Not stacked: no groups.
        let flat = store
            .summary(&day_query(days[0], days[2]), book(), "2026-11-29")
            .unwrap();
        assert!(flat.series_groups.is_empty() && flat.series.iter().all(|p| p.groups.is_empty()));
        // Five or fewer: no rest. By kind, labelled as people say it.
        let kinds = store
            .summary(
                &UsageQuery {
                    series_by: Some(SeriesBy::Kind),
                    ..day_query(days[0], days[2])
                },
                book(),
                "2026-11-29",
            )
            .unwrap();
        let labels: Vec<&str> = kinds
            .series_groups
            .iter()
            .map(|g| g.label.as_str())
            .collect();
        assert_eq!(labels, ["Turn"]);
    }

    fn at(day: &str, hour: i8) -> i64 {
        let d: jiff::civil::Date = day.parse().unwrap();
        d.at(hour, 10, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    /// `unit: hour` over a day or two gives every hour in order; longer ranges are refused.
    #[test]
    fn hours_over_two_days_at_most_and_days_over_731() {
        let h = Home::new("hours");
        let s = h.sink();
        for (seq, (day, hour)) in [
            ("2026-11-28", 23),
            ("2026-11-29", 9),
            ("2026-11-29", 9),
            ("2026-11-29", 14),
        ]
        .into_iter()
        .enumerate()
        {
            s.record(&UsageRecord {
                at_ms: at(day, hour),
                ..rec(day, "20261128-0900-aaaaaa", seq as u32 + 1)
            });
        }
        let store = Store::open(&h.paths);
        let q = UsageQuery {
            unit: Some(SeriesUnit::Hour),
            series_by: Some(SeriesBy::Model),
            ..day_query("2026-11-28", "2026-11-29")
        };
        let sum = store.summary(&q, book(), "2026-11-29").unwrap();
        assert_eq!(sum.series_unit, SeriesUnit::Hour);
        assert_eq!(sum.series.len(), 48);
        assert_eq!(sum.series[0].key, "2026-11-28T00");
        assert_eq!(sum.series[47].key, "2026-11-29T23");
        let busy: Vec<(&str, u64)> = sum
            .series
            .iter()
            .filter(|p| p.totals.requests > 0)
            .map(|p| (p.key.as_str(), p.totals.requests))
            .collect();
        assert_eq!(
            busy,
            [
                ("2026-11-28T23", 1),
                ("2026-11-29T09", 2),
                ("2026-11-29T14", 1)
            ]
        );
        assert_eq!(sum.total.requests, 4);
        assert_eq!(sum.series[33].groups.len(), 1);
        assert_eq!(sum.series[33].groups[0].requests, 2);

        let err = store
            .summary(
                &UsageQuery {
                    unit: Some(SeriesUnit::Hour),
                    ..day_query("2026-11-27", "2026-11-29")
                },
                book(),
                "2026-11-29",
            )
            .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(err.to_string(), "hours need a range of at most 2 days");
        let err = store
            .summary(
                &UsageQuery {
                    unit: Some(SeriesUnit::Day),
                    ..day_query("2024-01-01", "2026-11-29")
                },
                book(),
                "2026-11-29",
            )
            .unwrap_err();
        assert_eq!(err.to_string(), "days need a range of at most 731 days");
        // A year by day is the calendar of "When you work".
        let year = store
            .summary(
                &UsageQuery {
                    unit: Some(SeriesUnit::Day),
                    range: Some(UsageRange::Year),
                    group: UsageGroup::Model,
                    ..Default::default()
                },
                book(),
                "2026-11-29",
            )
            .unwrap();
        assert_eq!(
            (year.series_unit, year.series.len()),
            (SeriesUnit::Day, 365)
        );
    }

    #[test]
    fn iso_weeks_and_the_series_unit_at_their_edges() {
        let h = Home::new("weeks");
        let s = h.sink();
        for d in ["2026-12-28", "2027-01-03", "2027-01-04", "2027-02-01"] {
            s.record(&rec(d, "", 0));
        }
        let store = Store::open(&h.paths);
        let q = UsageQuery {
            from: Some("2026-12-28".into()),
            to: Some("2027-01-10".into()),
            group: UsageGroup::Week,
            ..Default::default()
        };
        let r = store.summary(&q, book(), "2027-03-01").unwrap();
        let rows: Vec<(&str, u64)> = r
            .rows
            .iter()
            .map(|r| (r.key.as_str(), r.totals.requests))
            .collect();
        assert_eq!(rows, [("2026-W53", 2), ("2027-W01", 1)]);
        let units = |from: &str, to: &str| {
            let q = UsageQuery {
                from: Some(from.into()),
                to: Some(to.into()),
                ..Default::default()
            };
            let s = store.summary(&q, book(), "2030-01-01").unwrap();
            (s.series_unit, s.series.len())
        };
        // 92 days are days; 93 are ISO weeks; 731 are months (usage-format.json).
        assert_eq!(units("2026-01-01", "2026-04-02"), (SeriesUnit::Day, 92));
        assert_eq!(units("2026-01-01", "2026-04-03").0, SeriesUnit::Week);
        assert_eq!(units("2026-01-01", "2027-12-31").0, SeriesUnit::Week);
        assert_eq!(units("2026-01-01", "2028-01-01"), (SeriesUnit::Month, 25));
        // Every week of the range, empty ones too, by ISO week.
        let (_, weeks) = units("2026-12-28", "2027-04-04");
        assert_eq!(weeks, 14);
    }

    #[test]
    fn a_second_summary_reads_no_ledger_and_nothing_under_sessions() {
        let h = Home::new("warm");
        seed_week(&h);
        let sessions = h.paths.sessions_dir();
        std::fs::create_dir_all(&sessions).unwrap();
        let store = Store::open(&h.paths);
        let q = week(UsageGroup::Session);
        let first = store.summary(&q, book(), "2026-11-29").unwrap();
        // Neither the sessions nor the ledger can be read now: a warm summary needs neither.
        std::fs::remove_dir_all(&sessions).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ledger = h.ledger("2026-11");
            std::fs::set_permissions(&ledger, std::fs::Permissions::from_mode(0o000)).unwrap();
            if std::fs::File::open(&ledger).is_err() {
                assert_eq!(store.summary(&q, book(), "2026-11-29").unwrap(), first);
                // A new reader (another process) reads the saved index, not the ledger.
                let other = Store::open(&h.paths);
                assert_eq!(other.summary(&q, book(), "2026-11-29").unwrap(), first);
            }
            std::fs::set_permissions(&ledger, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert!(!sessions.exists());
        // One more line: caught up.
        h.sink()
            .record(&rec("2026-11-29", "20261129-1200-dddddd", 1));
        let after = store.summary(&q, book(), "2026-11-29").unwrap();
        assert_eq!(after.total.requests, first.total.requests + 1);
    }

    #[test]
    fn garbage_is_skipped_a_torn_line_waits_and_a_truncated_ledger_folds_again() {
        let h = Home::new("garbage");
        let s = h.sink();
        s.record(&rec("2026-11-29", "a", 1));
        let ledger = h.ledger("2026-11");
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&ledger)
            .unwrap();
        f.write_all(b"{\"broken\"\n").unwrap();
        let whole = serde_json::to_string(&rec("2026-11-29", "a", 2)).unwrap();
        f.write_all(&whole.as_bytes()[..30]).unwrap();
        let store = Store::open(&h.paths);
        let q = week(UsageGroup::Model);
        let one = store.summary(&q, book(), "2026-11-29").unwrap();
        assert_eq!((one.total.requests, one.skipped), (1, Some(1)));
        f.write_all(&whole.as_bytes()[30..]).unwrap();
        f.write_all(b"\n").unwrap();
        let two = store.summary(&q, book(), "2026-11-29").unwrap();
        assert_eq!(two.total.requests, 2);
        drop(f);
        // Replaced by a shorter ledger (restored from a backup): folded from the start.
        std::fs::write(&ledger, format!("{whole}\n")).unwrap();
        let three = store.summary(&q, book(), "2026-11-29").unwrap();
        assert_eq!((three.total.requests, three.skipped), (1, None));
    }

    #[test]
    fn a_rebuild_equals_the_incremental_folds_and_a_month_rolls_over() {
        let h = Home::new("rebuild");
        let s = h.sink();
        let store = Store::open(&h.paths);
        let all = UsageQuery {
            range: Some(UsageRange::All),
            group: UsageGroup::Day,
            ..Default::default()
        };
        // Recording across midnight at a month's end, read between the lines.
        for i in 0..40u32 {
            let day = if i < 20 { "2026-11-30" } else { "2026-12-01" };
            s.record(&rec(day, "20261130-2300-eeeeee", i + 1));
            if i % 7 == 0 {
                store.summary(&all, book(), "2026-12-01").unwrap();
            }
        }
        let incremental = store.summary(&all, book(), "2026-12-01").unwrap();
        assert_eq!(incremental.rows.len(), 2);
        assert_eq!(incremental.total.requests, 40);
        assert!(h.ledger("2026-11").is_file() && h.ledger("2026-12").is_file());
        let idx = h.paths.usage_dir().join("2026-12.idx.json");
        assert!(idx.is_file(), "the index is saved beside the ledger");
        store.rebuild().unwrap();
        assert_eq!(
            store.summary(&all, book(), "2026-12-01").unwrap(),
            incremental
        );
        assert_eq!(
            Store::open(&h.paths)
                .summary(&all, book(), "2026-12-01")
                .unwrap(),
            incremental
        );
    }

    #[test]
    fn turns_are_counted_as_a_session_s_turn_number_changes() {
        let h = Home::new("turns");
        let s = h.sink();
        let at = |turn: u32, r: UsageRecord| UsageRecord {
            turn: Some(turn),
            ..r
        };
        let one = "20261128-0900-aaaaaa";
        // Turn 1 in two requests, then turn 2 with a compaction and a sub-agent's request.
        s.record(&at(1, rec("2026-11-28", one, 1)));
        s.record(&at(1, rec("2026-11-28", one, 2)));
        s.record(&at(2, rec("2026-11-28", one, 3)));
        s.record(&UsageRecord {
            kind: UsageKind::Compaction,
            ..at(2, rec("2026-11-28", one, 4))
        });
        s.record(&UsageRecord {
            session: Some(SessionId("20261128-0905-child1".into())),
            parent: Some(SessionId(one.into())),
            kind: UsageKind::SubAgent,
            ..at(2, rec("2026-11-28", "", 1))
        });
        // Another session on the plan, whose route does not report cache writes; its turn
        // continues the next day.
        let two = "20261128-1000-bbbbbb";
        let unreported = |day: &str, seq: u32| UsageRecord {
            usage: Usage {
                cache_write_reported: Some(false),
                ..plan(day, two, seq).usage
            },
            ..at(1, plan(day, two, seq))
        };
        s.record(&unreported("2026-11-28", 1));
        s.record(&unreported("2026-11-29", 2));
        // A local benchmark has no session and no turn.
        s.record(&local("2026-11-29", 0));

        let store = Store::open(&h.paths);
        let q = week(UsageGroup::Model);
        let first = store.summary(&q, book(), "2026-11-29").unwrap();
        assert_eq!(first.total.turns, Some(3));
        assert_eq!(first.total.cache_write_unreported, Some(2));
        let by_model = |m: &str| {
            first
                .rows
                .iter()
                .find(|r| r.key.ends_with(m))
                .unwrap()
                .totals
                .clone()
        };
        assert_eq!(by_model("claude-opus-5-5").turns, Some(2));
        assert_eq!(by_model("gpt-6.2-sol").turns, Some(1));
        assert_eq!(by_model("claude-opus-5-5").cache_write_unreported, None);
        // The same from a rebuild, from the saved indexes, and from the ledger itself
        // (`reprice` reads the records).
        store.rebuild().unwrap();
        assert_eq!(store.summary(&q, book(), "2026-11-29").unwrap(), first);
        let fresh = Store::open(&h.paths)
            .summary(&q, book(), "2026-11-29")
            .unwrap();
        assert_eq!(fresh, first);
        let repriced = store
            .summary(
                &UsageQuery {
                    reprice: true,
                    ..q.clone()
                },
                book(),
                "2026-11-29",
            )
            .unwrap();
        assert_eq!(repriced.total.turns, Some(3));
        assert_eq!(repriced.total.cache_write_unreported, Some(2));
    }

    #[test]
    fn an_index_of_the_last_version_is_folded_again_with_turns() {
        let h = Home::new("version");
        let s = h.sink();
        s.record(&rec("2026-11-28", "20261128-0900-aaaaaa", 1));
        let store = Store::open(&h.paths);
        let q = week(UsageGroup::Model);
        store.summary(&q, book(), "2026-11-29").unwrap();
        // An index written by the previous version, which kept no turns.
        let idx = h.paths.usage_dir().join("2026-11.idx.json");
        let text = std::fs::read_to_string(&idx).unwrap();
        assert!(text.starts_with("{\"v\":3,"), "{text}");
        let old = text
            .replacen("{\"v\":3,", "{\"v\":2,", 1)
            .replace(",\"turns\":1", "");
        std::fs::write(&idx, old).unwrap();
        let again = Store::open(&h.paths)
            .summary(&q, book(), "2026-11-29")
            .unwrap();
        assert_eq!(again.total.turns, Some(1));
    }

    #[test]
    fn two_writers_appending_a_thousand_lines_each_lose_none() {
        let h = Home::new("writers");
        let dir = h.paths.usage_dir();
        let run = |base: u32| {
            let dir = dir.clone();
            std::thread::spawn(move || {
                let s = LedgerSink::new(dir);
                for i in 0..1000 {
                    s.record(&rec("2026-11-29", "", base + i));
                }
            })
        };
        let (a, b) = (run(0), run(5000));
        let store = Store::open(&h.paths);
        // A reader catching up while they write sees whole lines only.
        for _ in 0..5 {
            let s = store
                .summary(&week(UsageGroup::Model), book(), "2026-11-29")
                .unwrap();
            assert_eq!(s.skipped, None);
        }
        a.join().unwrap();
        b.join().unwrap();
        let s = store
            .summary(&week(UsageGroup::Model), book(), "2026-11-29")
            .unwrap();
        assert_eq!((s.total.requests, s.skipped), (2000, None));
    }

    #[test]
    fn current_prices_reprice_each_record_with_its_tier() {
        let h = Home::new("reprice");
        let s = h.sink();
        let haiku = |prompt: u64, cost: f64| UsageRecord {
            model: "claude-haiku-5-5".into(),
            usage: Usage {
                input: prompt,
                output: 1_000_000,
                ..Default::default()
            },
            cost_usd: Some(cost),
            price: Some("shipped:2026-01-01:00000000".into()),
            ..rec("2026-11-29", "s", 1)
        };
        // Below the tier: 0.1 per million in, 0.5 out. Above 100,000 prompt tokens: 0.5 and 2.5.
        s.record(&haiku(100_000, 1.0));
        s.record(&haiku(200_000, 1.0));
        s.record(&plan("2026-11-29", "s", 2));
        s.record(&unpriced("2026-11-28", "s", 3));
        // An OpenAI prompt above `max_prompt` has no price today.
        s.record(&UsageRecord {
            provider: "openai".into(),
            model: "gpt-6.2-sol".into(),
            usage: Usage {
                input: 300_000,
                output: 10,
                ..Default::default()
            },
            ..rec("2026-11-29", "s", 4)
        });
        s.record(&local("2026-11-29", 0));
        let store = Store::open(&h.paths);
        let q = UsageQuery {
            reprice: true,
            ..week(UsageGroup::Day)
        };
        let r = store.summary(&q, book(), "2026-11-29").unwrap();
        let t = &r.total;
        // Recorded: 1 + 1 + 0.01 (the over-long one was priced when it ran).
        assert!((t.cost_usd.unwrap() - 2.01).abs() < 1e-9, "{t:?}");
        let now = (0.1 * 0.1 + 0.5) + (0.2 * 0.5 + 2.5);
        assert!((t.cost_now_usd.unwrap() - now).abs() < 1e-9, "{t:?}");
        assert_eq!(t.unpriced, Some(1));
        assert_eq!(
            t.unpriced_now,
            Some(2),
            "gpt-x, and the prompt over max_prompt"
        );
        // The plan at today's API price, by the openai row.
        let api = (500.0 * 2.0 + 100.0 * 10.0) / 1e6;
        assert!((t.api_equiv_now_usd.unwrap() - api).abs() < 1e-12, "{t:?}");
        let day28 = r.rows.iter().find(|r| r.key == "2026-11-28").unwrap();
        assert_eq!(
            (day28.totals.cost_now_usd, day28.totals.unpriced_now),
            (None, Some(1))
        );
        // Without reprice nothing of today's prices is said.
        let plain = store
            .summary(&week(UsageGroup::Day), book(), "2026-11-29")
            .unwrap();
        assert_eq!(plain.total.cost_now_usd, None);
        assert_eq!(plain.total.unpriced_now, None);
        // Longer than 366 days is refused.
        let year_and_more = UsageQuery {
            from: Some("2025-01-01".into()),
            reprice: true,
            ..Default::default()
        };
        let e = store
            .summary(&year_and_more, book(), "2026-11-29")
            .unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[test]
    fn records_come_newest_first_by_root_session_in_pages() {
        let h = Home::new("records");
        let s = h.sink();
        let root = "20261029-0900-rootaa";
        for i in 1..=6 {
            s.record(&rec("2026-10-30", root, i));
        }
        s.record(&UsageRecord {
            session: Some(SessionId("20261101-0900-childa".into())),
            parent: Some(SessionId(root.into())),
            kind: UsageKind::SubAgent,
            ..rec("2026-11-01", "", 1)
        });
        for i in 7..=9 {
            s.record(&rec("2026-11-02", root, i));
        }
        s.record(&rec("2026-11-02", "20261102-0900-otherr", 1));
        let store = Store::open(&h.paths);
        let q = UsageRecordsQuery {
            session: Some(SessionId(root.into())),
            limit: 4,
            ..Default::default()
        };
        let p1 = store.records(&q).unwrap();
        let seqs = |p: &low_types::UsagePage| p.records.iter().map(|r| r.seq).collect::<Vec<_>>();
        assert_eq!(seqs(&p1), [9, 8, 7, 1]);
        assert_eq!(p1.records[3].kind, UsageKind::SubAgent);
        assert!(p1.more);
        let row = p1.session.as_ref().unwrap();
        assert_eq!((row.key.as_str(), row.totals.requests), (root, 10));
        let p2 = store
            .records(&UsageRecordsQuery {
                before: p1.next.clone(),
                ..q.clone()
            })
            .unwrap();
        assert_eq!(seqs(&p2), [6, 5, 4, 3]);
        let p3 = store
            .records(&UsageRecordsQuery {
                before: p2.next.clone(),
                ..q.clone()
            })
            .unwrap();
        assert_eq!(seqs(&p3), [2, 1]);
        assert!(!p3.more && p3.next.is_none());
        // A range of every session, filtered by kind.
        let subs = store
            .records(&UsageRecordsQuery {
                kind: Some(UsageKind::SubAgent),
                from: Some("2026-11-01".into()),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(subs.records.len(), 1);
        assert!(subs.session.is_none());
        let e = store
            .records(&UsageRecordsQuery {
                before: Some("yesterday".into()),
                limit: 1,
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[test]
    fn rows_and_records_export_as_csv_and_json() {
        let h = Home::new("export");
        seed_week(&h);
        let store = Store::open(&h.paths);
        let q = week(UsageGroup::Model);
        let mut csv = Vec::new();
        let n = store
            .export(
                &q,
                ExportWhat::Rows,
                ExportFormat::Csv,
                &mut csv,
                book(),
                "2026-11-29",
            )
            .unwrap();
        let csv = String::from_utf8(csv).unwrap();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(n, 4);
        assert_eq!(lines[0], low_types::USAGE_CSV_COLUMNS.join(","));
        assert_eq!(lines.len(), 5);
        assert!(
            lines[1].starts_with("anthropic/claude-opus-5-5,claude-opus-5-5,metered,13,2,"),
            "{}",
            lines[1]
        );
        let plan = lines.iter().find(|l| l.starts_with("chatgpt/")).unwrap();
        let cells: Vec<&str> = plan.split(',').collect();
        assert_eq!(cells.len(), low_types::USAGE_CSV_COLUMNS.len());
        assert_eq!(cells[11], "", "the plan has no cost");
        assert_eq!(cells[12], "0.14");
        let mut json = Vec::new();
        store
            .export(
                &q,
                ExportWhat::Rows,
                ExportFormat::Json,
                &mut json,
                book(),
                "2026-11-29",
            )
            .unwrap();
        let s: low_types::UsageSummary = serde_json::from_slice(&json).unwrap();
        assert_eq!(s.rows.len(), 4);
        let mut recs = Vec::new();
        let n = store
            .export(
                &q,
                ExportWhat::Records,
                ExportFormat::Json,
                &mut recs,
                book(),
                "2026-11-29",
            )
            .unwrap();
        let recs: Vec<UsageRecord> = serde_json::from_slice(&recs).unwrap();
        assert_eq!(n as usize, recs.len());
        assert_eq!(
            recs.len(),
            7 * 3 + 6 + 4,
            "the week's records, not the 22nd's"
        );
        let mut rcsv = Vec::new();
        store
            .export(
                &q,
                ExportWhat::Records,
                ExportFormat::Csv,
                &mut rcsv,
                book(),
                "2026-11-29",
            )
            .unwrap();
        let rcsv = String::from_utf8(rcsv).unwrap();
        assert_eq!(rcsv.lines().count(), 1 + recs.len());
        assert!(
            rcsv.lines()
                .nth(1)
                .unwrap()
                .contains(",anthropic/claude-opus-5-5,metered,1,")
        );
        // Nothing recorded: a header, or an empty array.
        let empty = Home::new("export-empty");
        let mut out = Vec::new();
        let n = Store::open(&empty.paths)
            .export(
                &q,
                ExportWhat::Records,
                ExportFormat::Json,
                &mut out,
                book(),
                "2026-11-29",
            )
            .unwrap();
        assert_eq!((n, String::from_utf8(out).unwrap().as_str()), (0, "[]\n"));
    }

    // ---------------------------------------------------------------------------------------
    // Import

    fn write_log(path: &Path, lines: &[String]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }

    fn session_line(id: &str, cwd: &str, model: &str) -> String {
        format!(
            r#"{{"t":"session","v":1,"id":"{id}","cwd":"{cwd}","created":"2026-10-05 09:15","model":"{model}","low":"0.1.0"}}"#
        )
    }

    fn turn_line(requests: u32, input: u64, cost: Option<f64>) -> String {
        let cost = cost
            .map(|c| format!(r#","cost_usd":{c}"#))
            .unwrap_or_default();
        format!(
            r#"{{"t":"turn","stats":{{"usage":{{"input":{input},"cache_read":0,"cache_write":0,"output":10}},"read_ms":0.0,"gen_ms":0.0,"wall_ms":1500,"tool_ms":0,"requests":{requests}{cost}}}}}"#
        )
    }

    fn usage_line(r: &UsageRecord) -> String {
        format!(
            r#"{{"t":"usage","r":{}}}"#,
            serde_json::to_string(r).unwrap()
        )
    }

    fn item_line(bytes: usize) -> String {
        format!(
            r#"{{"t":"item","item":{{"id":1,"kind":"user","text":"{}"}}}}"#,
            "z".repeat(bytes)
        )
    }

    #[test]
    fn older_sessions_are_imported_once_and_only_what_is_missing() {
        let h = Home::new("import");
        let sessions = h.paths.sessions_dir().join("-work-api");
        // A legacy log: two turns with requests, one without, a 5 MB item between.
        let legacy = "20261005-0915-legacy";
        write_log(
            &sessions.join(format!("{legacy}.jsonl")),
            &[
                session_line(legacy, "/work/api", "anthropic/claude-opus-5-5"),
                item_line(5 * 1024 * 1024),
                turn_line(3, 900, Some(0.04)),
                turn_line(0, 0, None),
                r#"{"t":"resume","at":"2026-10-07 18:00","model":"chatgpt/gpt-6.2-sol"}"#.into(),
                turn_line(2, 400, Some(0.5)),
            ],
        );
        // A mixed log: a legacy turn, then a turn whose requests were recorded, and a
        // `/compact` outside any turn.
        let mixed = "20261006-1000-mixedd";
        let mut r1 = rec("2026-10-06", mixed, 1);
        r1.turn = Some(2);
        let mut r2 = rec("2026-10-06", mixed, 2);
        r2.turn = None;
        r2.kind = UsageKind::Compaction;
        write_log(
            &sessions.join(format!("{mixed}.jsonl")),
            &[
                session_line(mixed, "/work/api", "anthropic/claude-opus-5-5"),
                turn_line(1, 100, Some(0.01)),
                usage_line(&r1),
                turn_line(1, 1000, Some(0.03)),
                usage_line(&r2),
            ],
        );
        // A sub-agent's log beside it: its legacy turn is inside the parent's, but its usage
        // records are its own.
        let mut child = rec("2026-10-06", "20261006-1001-childd", 1);
        child.parent = Some(SessionId(mixed.into()));
        child.kind = UsageKind::SubAgent;
        write_log(
            &sessions
                .join(mixed)
                .join("agents/20261006-1001-childd.jsonl"),
            &[
                session_line(
                    "20261006-1001-childd",
                    "/work/api",
                    "anthropic/claude-opus-5-5",
                ),
                turn_line(4, 5000, Some(0.2)),
                usage_line(&child),
            ],
        );
        // The ledger already holds the mixed log's first record.
        h.sink().record(&r1);

        let cfg = Config::default();
        let seen = std::sync::Mutex::new(Vec::new());
        let progress = |d: u64, t: u64| seen.lock().unwrap().push((d, t));
        let r = usage::import(&h.paths, &cfg, &progress, &CancellationToken::new()).unwrap();
        assert_eq!(r.logs, 3);
        // Legacy: 2 + 1; recovered: the compaction and the child's record.
        assert_eq!((r.records, r.approx), (5, 3));
        assert_eq!(seen.lock().unwrap().last(), Some(&(3, 3)));
        assert_eq!(seen.lock().unwrap().first(), Some(&(0, 3)));
        let store = Store::open(&h.paths);
        assert!(store.imported());
        let marker: serde_json::Value = serde_json::from_slice(
            &std::fs::read(h.paths.usage_dir().join("import.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(marker["records"], 5);

        let page = store
            .records(&UsageRecordsQuery {
                session: Some(SessionId(legacy.into())),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        let got: Vec<_> = page
            .records
            .iter()
            .map(|r| {
                (
                    r.turn,
                    r.requests,
                    r.approx,
                    r.seq,
                    r.provider.as_str(),
                    r.billing,
                    r.cost_usd,
                    r.price.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                // The resumed part ran on the ChatGPT plan: no cost, by today's config.
                (Some(3), 2, true, 0, "chatgpt", Billing::Plan, None, None),
                (
                    Some(1),
                    3,
                    true,
                    0,
                    "anthropic",
                    Billing::Metered,
                    Some(0.04),
                    Some("legacy")
                ),
            ]
        );
        assert_eq!(page.records[1].day, "2026-10-05", "the session's day");
        assert_eq!(page.records[0].day, "2026-10-07", "the resume's day");
        assert_eq!(page.records[1].project, "/work/api");
        // The mixed log: only its legacy turn is approximate; its sub-agent counts once.
        let mixed_page = store
            .records(&UsageRecordsQuery {
                session: Some(SessionId(mixed.into())),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        let kinds: Vec<(UsageKind, bool)> = mixed_page
            .records
            .iter()
            .map(|r| (r.kind, r.approx))
            .collect();
        assert_eq!(kinds.len(), 4, "{kinds:?}");
        assert_eq!(kinds.iter().filter(|(_, a)| *a).count(), 1);
        assert_eq!(mixed_page.session.unwrap().totals.requests, 4);

        // Idempotent.
        let again = usage::import(&h.paths, &cfg, &|_, _| {}, &CancellationToken::new()).unwrap();
        assert_eq!((again.logs, again.records, again.approx), (3, 0, 0));
        // Recovery: the ledger is lost; the logs give back every request they hold.
        for e in std::fs::read_dir(h.paths.usage_dir()).unwrap().flatten() {
            std::fs::remove_file(e.path()).unwrap();
        }
        let back = usage::import(&h.paths, &cfg, &|_, _| {}, &CancellationToken::new()).unwrap();
        assert_eq!((back.records, back.approx), (6, 3));
    }

    #[test]
    fn a_cancelled_import_leaves_no_marker() {
        let h = Home::new("import-cancel");
        let id = "20261005-0915-cancel";
        write_log(
            &h.paths
                .sessions_dir()
                .join("-w")
                .join(format!("{id}.jsonl")),
            &[
                session_line(id, "/w", "anthropic/claude-opus-5-5"),
                turn_line(1, 1, None),
            ],
        );
        let cancel = CancellationToken::new();
        cancel.cancel();
        let r = usage::import(&h.paths, &Config::default(), &|_, _| {}, &cancel).unwrap();
        assert_eq!(r.logs, 0);
        assert!(!Store::open(&h.paths).imported());
    }

    #[test]
    fn the_report_says_the_range_the_models_and_this_session_and_never_imports() {
        let h = Home::new("report");
        let today = usage::today();
        let d: jiff::civil::Date = today.parse().unwrap();
        let ago = |n: i64| d.saturating_sub(jiff::Span::new().days(n)).to_string();
        let me = "20261123-0900-aaaaaa";
        // This session: today on two models, and 40 days ago (outside the week).
        h.sink().record(&rec(&ago(40), me, 1));
        h.sink().record(&rec(&today, me, 2));
        h.sink().record(&plan(&today, me, 3));
        // Another session this week.
        h.sink().record(&rec(&ago(3), "20261124-0900-bbbbbb", 1));
        let legacy = "20261005-0915-legacy";
        write_log(
            &h.paths
                .sessions_dir()
                .join("-w")
                .join(format!("{legacy}.jsonl")),
            &[
                session_line(legacy, "/w", "anthropic/claude-opus-5-5"),
                turn_line(1, 1, None),
            ],
        );
        let cfg = Config::default();
        let session = SessionId("20261123-0900-aaaaaa".into());
        let text = usage::report(&h.paths, &cfg, None, Some(&session));
        assert!(text.starts_with("Usage, the last 7 days ("), "{text}");
        assert!(text.contains("\n3 requests · "), "{text}");
        assert!(text.contains("Top models:"), "{text}");
        assert!(text.contains("anthropic/claude-opus-5-5"), "{text}");
        assert!(
            text.contains("Included in your ChatGPT plan · about $0.020 at API prices"),
            "{text}"
        );
        assert!(
            text.contains(
                "This session: 3 requests · 22.7K read (20K from cache) · 500 written · $0.020"
            ),
            "{text}"
        );
        assert!(
            text.contains("Older sessions are not counted yet: run `low usage` once."),
            "{text}"
        );
        assert!(
            !Store::open(&h.paths).imported(),
            "the report never imports"
        );
        let all = usage::report(&h.paths, &cfg, Some("all"), Some(&session));
        assert!(all.starts_with("Usage, everything recorded ("), "{all}");
        let mine = usage::report(&h.paths, &cfg, Some("session"), Some(&session));
        assert!(mine.starts_with("Usage, this session"), "{mine}");
        assert!(mine.contains("\n3 requests · "), "{mine}");
        let bad = usage::report(&h.paths, &cfg, Some("fortnight"), None);
        assert!(bad.starts_with("Unknown range `fortnight`"), "{bad}");
        let empty = Home::new("report-empty");
        let none = usage::report(&empty.paths, &cfg, Some("day"), None);
        assert!(none.contains("No requests yet."), "{none}");
        assert!(!empty.paths.usage_dir().exists(), "reading touches nothing");
    }

    /// The measured cost of a summary on a 100,000-record ledger (`cargo test --release -p
    /// low-core --test usage_store -- --ignored --nocapture timing`).
    #[test]
    #[ignore]
    fn timing_of_a_summary_over_100k_records() {
        let h = Home::new("timing");
        let s = h.sink();
        let today: jiff::civil::Date = "2026-11-29".parse().unwrap();
        let models = [
            ("anthropic", "claude-opus-5-5", Billing::Metered),
            ("anthropic", "claude-sonnet-5-5", Billing::Metered),
            ("chatgpt", "gpt-6.2-sol", Billing::Plan),
            ("local", "bonsai-2.5-27b", Billing::Local),
        ];
        for i in 0..100_000u32 {
            let day = today.saturating_sub(jiff::Span::new().days(i64::from(i % 365)));
            let (p, m, b) = models[(i % 4) as usize];
            let session = format!("2026{:04}-0900-s{:05}", i % 1000, i % 600);
            let mut r = rec(&day.to_string(), &session, i + 1);
            r.provider = p.into();
            r.model = m.into();
            r.billing = b;
            r.project = format!("/work/p{}", i % 12);
            if b != Billing::Metered {
                r.cost_usd = None;
            }
            s.record(&r);
        }
        let bytes: u64 = std::fs::read_dir(h.paths.usage_dir())
            .unwrap()
            .flatten()
            .map(|e| e.metadata().unwrap().len())
            .sum();
        let time = |store: &Store, range: UsageRange, group: UsageGroup| {
            let q = UsageQuery {
                range: Some(range),
                group,
                ..Default::default()
            };
            let t = std::time::Instant::now();
            let r = store.summary(&q, book(), "2026-11-29").unwrap();
            (t.elapsed(), r.total.requests)
        };
        let store = Store::open(&h.paths);
        let (cold_month, _) = time(&store, UsageRange::Month, UsageGroup::Model);
        let (cold_year, n) = time(&store, UsageRange::Year, UsageGroup::Model);
        let (warm_month, _) = time(&store, UsageRange::Month, UsageGroup::Model);
        let (warm_year, _) = time(&store, UsageRange::Year, UsageGroup::Model);
        let (warm_sessions, _) = time(&store, UsageRange::Year, UsageGroup::Session);
        let fresh = Store::open(&h.paths);
        let (indexed_year, _) = time(&fresh, UsageRange::Year, UsageGroup::Model);
        let rebuild = std::time::Instant::now();
        store.rebuild().unwrap();
        let rebuild = rebuild.elapsed();
        println!(
            "100k records ({} MB of ledger, {n} in the year): 30 days cold {cold_month:?}, \
         a year cold (the rest of it) {cold_year:?}; warm: 30 days {warm_month:?}, a year \
         {warm_year:?}, a year by session {warm_sessions:?}; a new reader with the indexes \
         saved, a year {indexed_year:?}; rebuild {rebuild:?}",
            bytes / 1_000_000
        );
        assert_eq!(n, 100_000);
    }

    /// The measured cost of recording one request as the engine does: one line appended to
    /// the session log, one to the ledger, and the price journal's check that it already
    /// has the price (`cargo test --release -p low-core --test usage_store -- --ignored
    /// --nocapture timing`).
    #[test]
    #[ignore]
    fn timing_of_recording_one_request() {
        use low_core::session::{Record, SessionLog};
        use std::time::{Duration, Instant};
        const N: u32 = 20_000;
        let h = Home::new("timing-record");
        let sink = h.sink();
        let id = "20261129-0915-k3f9aq";
        let mut log = SessionLog::open(
            &h.paths
                .sessions_dir()
                .join("api")
                .join(format!("{id}.jsonl")),
        )
        .unwrap();
        let rate = book()
            .rows()
            .into_iter()
            .find(|r| r.model == "claude-opus-5-5")
            .unwrap()
            .rate;
        let mut r = rec("2026-11-29", id, 1);
        r.project = "/work/api-server".into();
        let one = |r: &mut UsageRecord, log: &mut SessionLog, sink: &LedgerSink| {
            r.seq += 1;
            r.at_ms += 1;
            sink.price(&r.provider, &r.model, &rate, None);
            log.write(&Record::Usage { r: r.clone() });
            sink.record(r);
        };
        // The first opens the ledger and reads the price journal.
        let t = Instant::now();
        one(&mut r, &mut log, &sink);
        let first = t.elapsed();
        let mut each = Vec::with_capacity(N as usize);
        for _ in 0..N {
            let t = Instant::now();
            one(&mut r, &mut log, &sink);
            each.push(t.elapsed());
        }
        each.sort();
        let mean = each.iter().sum::<Duration>() / N;
        let at = |q: f64| each[((f64::from(N) * q) as usize).min(each.len() - 1)];
        let line = serde_json::to_string(&r).unwrap().len() + 1;
        println!(
            "recording one request ({line} bytes in the ledger, a few more in the session log): \
             the first {first:?}; then, over {N}, mean {mean:?}, median {:?}, 99th \
             percentile {:?}, slowest {:?}",
            at(0.5),
            at(0.99),
            each[each.len() - 1]
        );
        let ledger = h.ledger("2026-11");
        let (records, skipped) = usage::ledger::read_ledger(&ledger).unwrap();
        assert_eq!((records.len() as u32, skipped), (N + 1, 0));
    }
}
