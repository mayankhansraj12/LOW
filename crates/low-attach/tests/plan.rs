//! The plan (plan 3.2, 5.1, 5.3, 6.2, 7.4): for each route's limits, the form, the
//! tokens, the offers and the words; the token rules against the providers' tables; the
//! label lines of 3.3; and the image vector of `tests/fixtures/ui/attach-format.json`.

use low_attach::{
    BlobId, FileBlock, FileFacts, FileForm, FileKind, FilePart, FilePlan, ImageTokens, InputLimits,
    Level, Room, Sent, SentAs, fit, image_tokens, label, plan, total,
};
use low_types::{FileSend, LeftOut, OfferId, Route};
use low_view::attach as words;

const MB: u64 = 1024 * 1024;

fn blob() -> BlobId {
    BlobId::parse(&"9f2c".repeat(16)).unwrap()
}

fn file(name: &str, media_type: &str, kind: FileKind, bytes: u64, facts: FileFacts) -> FileBlock {
    FileBlock {
        blob: blob(),
        name: name.into(),
        media_type: media_type.into(),
        kind,
        bytes,
        facts,
        n: 1,
        form: FileForm::Auto,
        part: None,
        edge: None,
    }
}

fn screenshot() -> FileBlock {
    file(
        "screenshot.png",
        "image/png",
        FileKind::Image,
        1_843_200,
        FileFacts {
            width: Some(3840),
            height: Some(2160),
            ..FileFacts::default()
        },
    )
}

fn report(bytes: u64, pages: u32, text_bytes: u64) -> FileBlock {
    file(
        "report.pdf",
        "application/pdf",
        FileKind::Pdf,
        bytes,
        FileFacts {
            pages: Some(pages),
            text_layer: Some(true),
            text_bytes: Some(text_bytes),
            ..FileFacts::default()
        },
    )
}

fn scan(pages: u32) -> FileBlock {
    file(
        "scan.pdf",
        "application/pdf",
        FileKind::Pdf,
        2_000_000,
        FileFacts {
            pages: Some(pages),
            text_layer: Some(false),
            text_bytes: Some(40),
            ..FileFacts::default()
        },
    )
}

fn image_types(types: &[&str]) -> Vec<String> {
    types.iter().map(|t| t.to_string()).collect()
}

/// The routes of plan 4.2.
fn anthropic() -> InputLimits {
    InputLimits {
        route: Route::Anthropic,
        vision: true,
        pdf: true,
        image_types: image_types(&["image/png", "image/jpeg", "image/gif", "image/webp"]),
        image_edge: 2576,
        image_max_bytes: 5 * MB,
        image_tokens: ImageTokens::Patch {
            px: 28,
            max_tokens: 4784,
            times_1000: 1000,
        },
        max_images: 100,
        pdf_max_pages: 600,
        pdf_max_bytes: 32 * MB,
        pdf_page_tokens: 1568,
        pdf_detail: false,
        files_room: None,
    }
}

fn anthropic_unknown() -> InputLimits {
    InputLimits {
        image_edge: 1568,
        image_tokens: ImageTokens::Patch {
            px: 28,
            max_tokens: 1568,
            times_1000: 1000,
        },
        pdf_max_pages: 100,
        ..anthropic()
    }
}

fn openai() -> InputLimits {
    InputLimits {
        route: Route::OpenAi,
        image_edge: 2048,
        image_tokens: ImageTokens::Patch {
            px: 32,
            max_tokens: 3000,
            times_1000: 1200,
        },
        pdf_page_tokens: 3000,
        ..anthropic()
    }
}

fn chatgpt_plan() -> InputLimits {
    InputLimits {
        route: Route::ChatgptPlan,
        image_edge: 1568,
        image_max_bytes: 250_000,
        files_room: Some(768 * 1024),
        pdf_detail: true,
        ..openai()
    }
}

fn compatible() -> InputLimits {
    InputLimits {
        route: Route::Compatible,
        vision: true,
        pdf: false,
        image_types: image_types(&["image/png", "image/jpeg"]),
        image_edge: 1568,
        image_max_bytes: 5 * MB,
        image_tokens: ImageTokens::Flat { tokens: 1500 },
        max_images: 20,
        ..InputLimits::text_only()
    }
}

fn llama_with_projector() -> InputLimits {
    InputLimits {
        route: Route::LlamaServer,
        vision: true,
        pdf: false,
        image_types: image_types(&["image/png", "image/jpeg"]),
        image_edge: 1024,
        image_max_bytes: 2 * MB,
        image_tokens: ImageTokens::Flat { tokens: 1024 },
        max_images: 8,
        ..InputLimits::text_only()
    }
}

fn room(free: u32) -> Room {
    Room {
        model: "claude-opus-5-5".into(),
        free_tokens: free,
        bytes_per_token: 4.0,
        input_usd_per_mtok: Some(5.0),
        ..Room::default()
    }
}

fn bonsai(free: u32) -> Room {
    Room {
        model: "bonsai-2.5-27b".into(),
        free_tokens: free,
        bytes_per_token: 4.0,
        read_tps: Some(400.0),
        ..Room::default()
    }
}

fn offer_ids(p: &FilePlan) -> Vec<OfferId> {
    p.offers.iter().map(|o| o.id).collect()
}

fn offer_send(p: &FilePlan, id: OfferId) -> FileSend {
    p.offers
        .iter()
        .find(|o| o.id == id)
        .and_then(|o| o.send.clone())
        .unwrap_or_else(|| panic!("no {id:?} in {:?}", p.offers))
}

// ---------------------------------------------------------------------------------------
// The token rules

#[test]
fn image_tokens_follow_the_providers_tables() {
    let claude = ImageTokens::Patch {
        px: 28,
        max_tokens: 4784,
        times_1000: 1000,
    };
    assert_eq!(image_tokens(1000, 1000, &claude), 1296);
    let gpt6 = ImageTokens::Patch {
        px: 32,
        max_tokens: 3000,
        times_1000: 1200,
    };
    assert_eq!(image_tokens(1024, 1024, &gpt6), 1229);
    let gpt4o = ImageTokens::Tiles {
        base: 85,
        tile: 170,
    };
    assert_eq!(image_tokens(1024, 1024, &gpt4o), 765);
    assert_eq!(image_tokens(512, 512, &gpt4o), 255);
    assert_eq!(image_tokens(4096, 2048, &gpt4o), 85 + 170 * 6);
    assert_eq!(
        image_tokens(10, 10, &ImageTokens::Flat { tokens: 1500 }),
        1500
    );
    assert_eq!(image_tokens(0, 10, &claude), 0);
}

#[test]
fn fit_shrinks_to_the_edge_then_to_the_token_cap() {
    let old = ImageTokens::Patch {
        px: 28,
        max_tokens: 1568,
        times_1000: 1000,
    };
    assert_eq!(fit(3840, 2160, 1568, &old), (1456, 819));
    assert_eq!(fit(800, 600, 1568, &old), (800, 600), "never larger");
    assert_eq!(
        fit(600, 800, 500, &ImageTokens::Flat { tokens: 1 }),
        (375, 500)
    );
    let new = ImageTokens::Patch {
        px: 28,
        max_tokens: 4784,
        times_1000: 1000,
    };
    // 69 × 69 patches is 4,761; 70 × 70 is over: 69 × 28 px a side.
    assert_eq!(fit(4000, 4000, 2576, &new), (1932, 1932));
    assert_eq!(image_tokens(1932, 1932, &new), 4761);
}

#[test]
fn the_image_vector_of_attach_format_holds() {
    let text = include_str!("../../../tests/fixtures/ui/attach-format.json");
    let v: serde_json::Value = serde_json::from_str(text).unwrap();
    let case = v["facts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["file"]["name"] == "screenshot.png")
        .unwrap();
    let file: FileBlock = serde_json::from_value(case["file"].clone()).unwrap();
    let p = plan(&file, &anthropic_unknown(), &room(200_000));
    assert_eq!(p.sent, SentAs::Native);
    assert_eq!(
        Some(u64::from(p.width.unwrap())),
        case["plan"]["width"].as_u64()
    );
    assert_eq!(
        Some(u64::from(p.height.unwrap())),
        case["plan"]["height"].as_u64()
    );
    let (w, h) = (p.width.unwrap(), p.height.unwrap());
    assert_eq!(
        Some(u64::from(image_tokens(
            w,
            h,
            &anthropic_unknown().image_tokens
        ))),
        case["plan"]["tokens"].as_u64()
    );
    assert!(p.facts.starts_with("1456 × 819 · "), "{}", p.facts);
    assert!(p.facts.ends_with(" · ≈ 1.6K tok"), "{}", p.facts);
}

// ---------------------------------------------------------------------------------------
// Images

#[test]
fn an_image_goes_natively_where_the_model_sees() {
    let p = plan(&screenshot(), &anthropic(), &room(500_000));
    assert_eq!((p.sent, p.level), (SentAs::Native, Level::Info));
    let (w, h) = (p.width.unwrap(), p.height.unwrap());
    assert!(w <= 2576 && image_tokens(w, h, &anthropic().image_tokens) <= 4784);
    assert!(p.offers.is_empty());
    // A PNG small enough goes as it is.
    let small = file(
        "s.png",
        "image/png",
        FileKind::Image,
        40_000,
        FileFacts {
            width: Some(800),
            height: Some(600),
            ..FileFacts::default()
        },
    );
    let p = plan(&small, &anthropic(), &room(500_000));
    assert_eq!((p.width, p.height, p.bytes), (Some(800), Some(600), 40_000));
    // A size the user chose binds below the route's.
    let mut chosen = screenshot();
    chosen.edge = Some(1024);
    let p = plan(&chosen, &anthropic(), &room(500_000));
    assert_eq!(p.width.unwrap().max(p.height.unwrap()), 1024);
}

#[test]
fn an_image_on_a_model_that_does_not_see_cannot_go() {
    let p = plan(&screenshot(), &InputLimits::text_only(), &bonsai(100_000));
    assert_eq!((p.sent, p.level, p.tokens), (SentAs::None, Level::Error, 0));
    assert_eq!(
        p.note.as_deref(),
        Some("bonsai-2.5-27b does not read images.")
    );
    assert_eq!(p.short.as_deref(), Some("this model does not read images"));
    assert_eq!(offer_ids(&p), [OfferId::Model, OfferId::Remove]);
    assert_eq!(p.offers[0].label, "Choose another model");
    assert_eq!(p.facts, "3840 × 2160 · 1.8 MB");
}

#[test]
fn an_image_too_big_for_the_plan_route_offers_a_smaller_one() {
    let mut r = room(500_000);
    r.files_bytes = 650_000;
    r.files_room = Some(768 * 1024);
    let p = plan(&screenshot(), &chatgpt_plan(), &r);
    assert_eq!(p.level, Level::Warn);
    assert!(
        p.bytes <= 250_000,
        "stepped down to the route's image bytes"
    );
    assert_eq!(
        p.note.as_deref(),
        Some(
            "This chat already carries 0.6 MB of files; the ChatGPT plan route takes about 0.7 MB."
        )
    );
    assert_eq!(offer_ids(&p), [OfferId::Smaller, OfferId::Remove]);
    assert_eq!(p.offers[0].label, "Send it smaller (1024 px)");
    assert_eq!(offer_send(&p, OfferId::Smaller).edge, Some(1024));
}

// ---------------------------------------------------------------------------------------
// PDFs

#[test]
fn a_small_pdf_goes_itself_to_claude() {
    let f = report(1_843_200, 12, 31_880);
    let p = plan(&f, &anthropic(), &room(900_000));
    assert_eq!((p.sent, p.level), (SentAs::Native, Level::Info));
    // Its text (31,880 / 4) and 1,568 a page, and the label.
    let label = p.tokens - 7970 - 12 * 1568;
    assert!((1..40).contains(&label), "{}", p.tokens);
    assert_eq!(p.bytes, 1_843_200);
    assert_eq!(
        p.facts,
        format!("PDF · 12 pages · ≈ {} tok", words::tok(p.tokens))
    );
}

#[test]
fn a_big_pdf_goes_as_text_with_the_original_offered() {
    let f = report(9 * MB, 120, 318_800);
    let p = plan(&f, &anthropic(), &room(900_000));
    assert_eq!((p.sent, p.level), (SentAs::Text, Level::Info));
    assert_eq!(p.note.as_deref(), Some(words::AUTO_TEXT_NOTE));
    assert_eq!(offer_ids(&p), [OfferId::Original]);
    assert!(
        p.offers[0].label.starts_with("Send the original ("),
        "{}",
        p.offers[0].label
    );
    assert_eq!(offer_send(&p, OfferId::Original).form, FileForm::Native);
    assert!(
        p.facts.starts_with("PDF · 120 pages · as text · ≈ "),
        "{}",
        p.facts
    );
    // A quarter of the room left is the other bound: a small PDF in a full chat.
    let p = plan(&report(MB, 12, 31_880), &anthropic(), &room(60_000));
    assert_eq!(p.sent, SentAs::Text);
    assert_eq!(offer_ids(&p), [OfferId::Original]);
}

#[test]
fn a_pdf_where_the_model_does_not_read_pdfs_is_text() {
    let p = plan(&report(MB, 12, 31_880), &compatible(), &bonsai(100_000));
    assert_eq!((p.sent, p.level), (SentAs::Text, Level::Info));
    assert_eq!(
        p.note.as_deref(),
        Some(
            "bonsai-2.5-27b does not read PDFs itself, so LOW sends this one as text. Pictures in it are left out."
        )
    );
    assert!(p.offers.is_empty());
    assert!(p.secs.is_some(), "a local model's reading time");
}

#[test]
fn a_pdf_on_chat_completions_says_up_to() {
    let p = plan(&report(MB, 12, 31_880), &openai(), &room(900_000));
    assert_eq!(p.sent, SentAs::Native);
    assert!(p.facts.contains(" · up to "), "{}", p.facts);
    let p = plan(&report(MB, 12, 31_880), &chatgpt_plan(), &room(900_000));
    assert!(
        !p.facts.contains("up to"),
        "the plan route sets the detail: {}",
        p.facts
    );
}

#[test]
fn a_pdf_longer_than_the_room_offers_its_first_pages() {
    let mut f = report(9_000_000, 212, 1_240_000);
    f.form = FileForm::Native;
    let p = plan(&f, &anthropic(), &room(182_000));
    assert_eq!(p.level, Level::Warn);
    let note = p.note.clone().unwrap();
    assert!(note.starts_with("report.pdf is about "), "{note}");
    assert!(note.ends_with("; this chat has room for 182K."), "{note}");
    assert_eq!(p.short.as_deref(), Some("too long for this chat"));
    assert_eq!(offer_ids(&p), [OfferId::Pages, OfferId::Remove]);
    let pages = offer_send(&p, OfferId::Pages);
    assert_eq!(pages.form, FileForm::Text);
    let [a, b] = pages.part.unwrap().pages.unwrap();
    assert_eq!(a, 1);
    assert_eq!(p.offers[0].label, format!("Send pages 1–{b}"));
    // That part, planned, fits.
    let mut part = f.clone();
    part.form = pages.form;
    part.part = pages.part;
    let p = plan(&part, &anthropic(), &room(182_000));
    assert_eq!((p.sent, p.level), (SentAs::Text, Level::Info));
    assert!(p.tokens <= 182_000);
    assert!(
        p.facts
            .starts_with(&format!("PDF · pages 1–{b} of 212 · as text · ≈ ")),
        "{}",
        p.facts
    );
}

#[test]
fn a_pdf_over_the_page_limit_says_so() {
    let mut f = report(20 * MB, 812, 400_000);
    f.name = "manual.pdf".into();
    f.form = FileForm::Native;
    let p = plan(&f, &anthropic(), &room(900_000));
    assert_eq!(p.level, Level::Warn);
    assert_eq!(
        p.note.as_deref(),
        Some("manual.pdf has 812 pages; Claude reads at most 600 at once.")
    );
    assert_eq!(offer_ids(&p), [OfferId::Text, OfferId::Remove]);
    assert!(p.offers[0].label.starts_with("Send as text ("));
}

#[test]
fn a_pdf_too_big_for_the_plan_route_offers_its_text() {
    let mut f = report(4_404_019, 12, 210_000);
    f.form = FileForm::Native;
    let p = plan(&f, &chatgpt_plan(), &room(900_000));
    assert_eq!(p.level, Level::Warn);
    assert_eq!(
        p.note.as_deref(),
        Some(
            "report.pdf is 4.2 MB; the ChatGPT plan route takes about 0.7 MB of files per request."
        )
    );
    assert_eq!(offer_ids(&p), [OfferId::Text, OfferId::Remove]);
    assert_eq!(p.offers[0].label, "Send as text (0.2 MB)");
    // Left to LOW, it goes as text at once.
    f.form = FileForm::Auto;
    let p = plan(&f, &chatgpt_plan(), &room(900_000));
    assert_eq!((p.sent, p.level), (SentAs::Text, Level::Info));
}

#[test]
fn a_scan_goes_itself_or_as_pages_or_not_at_all() {
    // Claude reads it.
    let p = plan(&scan(12), &anthropic(), &room(900_000));
    assert_eq!((p.sent, p.level), (SentAs::Native, Level::Info));
    // A model that does not see.
    let p = plan(&scan(12), &InputLimits::text_only(), &bonsai(100_000));
    assert_eq!((p.sent, p.level), (SentAs::None, Level::Error));
    assert_eq!(
        p.note.as_deref(),
        Some(
            "scan.pdf has no text, only pictures of pages, and bonsai-2.5-27b does not read images."
        )
    );
    assert_eq!(offer_ids(&p), [OfferId::Model, OfferId::Remove]);
    // A model that sees but does not read PDFs.
    let p = plan(&scan(12), &llama_with_projector(), &bonsai(100_000));
    if low_attach::RENDERER {
        assert_eq!((p.sent, p.level), (SentAs::Pages, Level::Warn));
        assert_eq!(
            p.note.as_deref(),
            Some("scan.pdf has no text. LOW can send its pages as images.")
        );
        assert_eq!(offer_ids(&p), [OfferId::Pages, OfferId::Remove]);
        assert_eq!(p.offers[0].label, "Send pages 1–8 as images");
        let send = offer_send(&p, OfferId::Pages);
        assert_eq!(send.form, FileForm::Pages);
        // Chosen, it goes.
        let mut chosen = scan(12);
        chosen.form = send.form;
        chosen.part = send.part;
        let p = plan(&chosen, &llama_with_projector(), &bonsai(100_000));
        assert_eq!((p.sent, p.level), (SentAs::Pages, Level::Info));
        assert_eq!(p.tokens, 8 * 1024 + p.tokens % 1024);
        assert!(
            p.facts.starts_with("PDF · pages 1–8 as images · ≈ "),
            "{}",
            p.facts
        );
    } else {
        assert_eq!((p.sent, p.level), (SentAs::None, Level::Error));
        assert_eq!(
            p.note.as_deref(),
            Some("scan.pdf has no text, and this build of LOW cannot draw PDF pages.")
        );
    }
}

// ---------------------------------------------------------------------------------------
// Text kinds

fn log(lines: u32, bytes: u64) -> FileBlock {
    file(
        "server.log",
        "text/plain",
        FileKind::Text,
        bytes,
        FileFacts {
            lines: Some(lines),
            text_bytes: Some(bytes),
            ..FileFacts::default()
        },
    )
}

#[test]
fn text_goes_as_text_and_a_long_one_offers_its_ends() {
    let notes = file(
        "notes.md",
        "text/markdown",
        FileKind::Text,
        9000,
        FileFacts {
            lines: Some(212),
            text_bytes: Some(9000),
            ..FileFacts::default()
        },
    );
    let p = plan(&notes, &InputLimits::text_only(), &bonsai(100_000));
    assert_eq!((p.sent, p.level), (SentAs::Text, Level::Info));
    assert_eq!(
        p.facts,
        format!("Markdown · 212 lines · ≈ {} tok", words::tok(p.tokens))
    );

    let p = plan(&log(13_000, 900_000), &anthropic(), &room(100_000));
    assert_eq!(p.level, Level::Warn);
    assert_eq!(
        offer_ids(&p),
        [OfferId::Tail, OfferId::Head, OfferId::Remove]
    );
    let tail = offer_send(&p, OfferId::Tail).part.unwrap().lines.unwrap();
    let head = offer_send(&p, OfferId::Head).part.unwrap().lines.unwrap();
    let n = head[1];
    assert_eq!(n % 1000, 0);
    assert_eq!(tail, [13_000 - n + 1, 13_000]);
    assert_eq!(
        p.offers[0].label,
        format!("Send the last {} lines", low_view::format::count(n))
    );
    // The last lines, planned, fit.
    let mut part = log(13_000, 900_000);
    part.part = Some(FilePart {
        pages: None,
        lines: Some(tail),
    });
    let p = plan(&part, &anthropic(), &room(100_000));
    assert_eq!((p.sent, p.level), (SentAs::Text, Level::Info));
    assert!(p.facts.starts_with(&format!(
        "Text · lines {}–13,000 of 13,000 · ≈ ",
        low_view::format::count(tail[0])
    )));
}

#[test]
fn office_files_are_text_on_every_route() {
    let sheet = file(
        "budget.xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        FileKind::Sheet,
        80_000,
        FileFacts {
            sheets: Some(3),
            rows: Some(1204),
            text_bytes: Some(72_000),
            ..FileFacts::default()
        },
    );
    for limits in [anthropic(), compatible(), InputLimits::text_only()] {
        let p = plan(&sheet, &limits, &room(500_000));
        assert_eq!((p.sent, p.level), (SentAs::Text, Level::Info));
        assert!(
            p.facts
                .starts_with("Spreadsheet · 3 sheets · first 1,000 rows each · ≈ "),
            "{}",
            p.facts
        );
    }
}

// ---------------------------------------------------------------------------------------
// The total

#[test]
fn the_total_says_what_the_tray_costs() {
    let r = room(900_000);
    let plans = vec![
        plan(&screenshot(), &anthropic(), &r),
        plan(&report(MB, 12, 31_880), &anthropic(), &r),
    ];
    let t = total(&plans, &r);
    assert_eq!(t.files, 2);
    assert_eq!(t.tokens, plans[0].tokens + plans[1].tokens);
    assert!(t.fits);
    let cost = t.cost_usd.unwrap();
    assert!((cost - f64::from(t.tokens) * 5.0 / 1e6).abs() < 1e-9);
    assert_eq!(
        t.line,
        format!(
            "2 files · ≈ {} tokens · about {} to read once",
            words::tok(t.tokens),
            words::cost(cost)
        )
    );

    // A local model: minutes to read.
    let r = bonsai(100_000);
    let plans = vec![plan(&report(MB, 12, 120_000), &compatible(), &r)];
    let t = total(&plans, &r);
    assert!(
        t.line.contains(" · about ") && t.line.ends_with(" to read"),
        "{}",
        t.line
    );
    assert!(t.secs.is_some() && t.cost_usd.is_none());

    // The plan route: bytes of its room.
    let mut r = room(900_000);
    r.input_usd_per_mtok = None;
    r.files_room = Some(768 * 1024);
    let small = file(
        "s.png",
        "image/png",
        FileKind::Image,
        200_000,
        FileFacts {
            width: Some(800),
            height: Some(600),
            ..FileFacts::default()
        },
    );
    let t = total(&[plan(&small, &chatgpt_plan(), &r)], &r);
    assert!(t.line.ends_with(" · 0.2 of 0.7 MB"), "{}", t.line);
    assert!(t.fits);

    // Over the room left.
    let r = room(1_000);
    let t = total(&[plan(&report(MB, 12, 31_880), &anthropic(), &r)], &r);
    assert!(!t.fits);
}

// ---------------------------------------------------------------------------------------
// Labels (plan 3.3)

#[test]
fn labels_are_as_the_plan_writes_them() {
    let native = |w, h| Sent::Native {
        width: Some(w),
        height: Some(h),
    };
    let mut img = screenshot();
    assert_eq!(
        label(6, &img, &native(1456, 819)),
        "[#6.f1] screenshot.png (image, 1456 × 819)"
    );
    assert_eq!(
        label(
            6,
            &img,
            &Sent::LeftOut(LeftOut::Unread {
                model: "bonsai-2.5-27b".into()
            })
        ),
        "[#6.f1] screenshot.png (image; bonsai-2.5-27b does not read images, so it is left out)"
    );
    img.n = 2;
    assert_eq!(
        label(6, &img, &Sent::LeftOut(LeftOut::Missing)),
        "[#6.f2] screenshot.png (removed)"
    );

    let mut pdf = report(MB, 12, 31_880);
    pdf.n = 2;
    let none = Sent::Native {
        width: None,
        height: None,
    };
    assert_eq!(label(6, &pdf, &none), "[#6.f2] report.pdf (PDF, 12 pages)");
    assert_eq!(
        label(6, &pdf, &Sent::Text { part: None }),
        "[#6.f2] report.pdf (PDF, 12 pages, as text: pictures are left out)"
    );
    assert_eq!(
        label(
            6,
            &pdf,
            &Sent::Text {
                part: Some(FilePart {
                    pages: Some([1, 58]),
                    lines: None
                })
            }
        ),
        "[#6.f2] report.pdf (PDF, pages 1 to 58 of 12, as text: pictures are left out)"
    );
    let mut s = scan(12);
    s.n = 2;
    assert_eq!(
        label(6, &s, &Sent::Pages { pages: [3, 5] }),
        "[#6.f2] scan.pdf (PDF, pages 3 to 5 of 12, as images)"
    );
    assert_eq!(
        label(6, &pdf, &Sent::LeftOut(LeftOut::Removed)),
        "[#6.f2] report.pdf (removed)"
    );

    let mut notes = file(
        "notes.md",
        "text/markdown",
        FileKind::Text,
        9000,
        FileFacts {
            lines: Some(212),
            ..FileFacts::default()
        },
    );
    notes.n = 3;
    assert_eq!(
        label(6, &notes, &Sent::Text { part: None }),
        "[#6.f3] notes.md (Markdown, 212 lines)"
    );
    let mut server = log(13_000, 900_000);
    server.n = 3;
    assert_eq!(
        label(
            6,
            &server,
            &Sent::Text {
                part: Some(FilePart {
                    pages: None,
                    lines: Some([9001, 13_000])
                })
            }
        ),
        "[#6.f3] server.log (Text, lines 9,001 to 13,000 of 13,000)"
    );

    let mut sheet = file(
        "budget.xlsx",
        "x",
        FileKind::Sheet,
        1,
        FileFacts {
            sheets: Some(3),
            rows: Some(1204),
            ..FileFacts::default()
        },
    );
    sheet.n = 4;
    assert_eq!(
        label(6, &sheet, &Sent::Text { part: None }),
        "[#6.f4] budget.xlsx (spreadsheet, 3 sheets, as text: the first 1,000 rows of each)"
    );
    let mut doc = file("brief.docx", "x", FileKind::Doc, 1, FileFacts::default());
    doc.n = 5;
    assert_eq!(
        label(6, &doc, &Sent::Text { part: None }),
        "[#6.f5] brief.docx (Word document, as text: pictures are left out)"
    );
    let mut deck = file(
        "deck.pptx",
        "x",
        FileKind::Slides,
        1,
        FileFacts {
            pages: Some(24),
            ..FileFacts::default()
        },
    );
    deck.n = 6;
    assert_eq!(
        label(6, &deck, &Sent::Text { part: None }),
        "[#6.f6] deck.pptx (24 slides, as text)"
    );
}
