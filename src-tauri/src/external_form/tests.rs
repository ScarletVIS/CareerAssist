use super::*;

fn posting() -> Url {
    Url::parse("https://careers.example.org/jobs/42").unwrap()
}
const FORM: &str = r#"<form id="job-application" method="post" action="/jobs/42/apply">
    <input type="hidden" name="csrf" value="session-token">
    <input name="name" autocomplete="name"><input type="email" name="email" required>
    <label for="c">Резюме</label><textarea id="c" name="candidate_cv" required></textarea>
    <textarea name="cover_letter" maxlength="32"></textarea>
    <input type="checkbox" name="newsletter" checked>
    <button type="submit" name="send" value="apply">Отправить отклик</button>
    </form>"#;

fn applicant() -> Applicant {
    Applicant {
        name: "Test Applicant".into(),
        email: "candidate@example.org".into(),
        resume: "Saved CV".into(),
        letter: "My letter".into(),
    }
}

#[test]
fn review_accepts_a_fresh_session_but_not_a_different_form_or_payload() {
    let key = |html: &str, applicant: &Applicant| {
        let parse::Page::Form(spec) = parse::page(&posting(), html).unwrap() else {
            panic!()
        };
        Form {
            posting: posting(),
            page: posting(),
            spec,
            jar: Arc::new(Jar::default()),
        }
        .review_key(applicant)
        .unwrap()
    };
    let saved = key(FORM, &applicant());
    assert_eq!(
        saved,
        key(&FORM.replace("session-token", "fresh"), &applicant())
    );
    for modified in [
        FORM.replace("/jobs/42/apply", "/jobs/43/apply"),
        FORM.replace("candidate_cv", "other_field"),
        FORM.replace("value=\"apply\"", "value=\"different-job\""),
        FORM.replace("cover_letter", "other_field"),
    ] {
        assert_ne!(saved, key(&modified, &applicant()));
    }
    let mut changed = applicant();
    changed.letter = "A different letter".into();
    assert_ne!(saved, key(FORM, &changed));
}

#[test]
fn reviewed_edit_preserves_the_original_form_check_and_validates_the_final_letter() {
    let form = |html: &str| {
        let parse::Page::Form(spec) = parse::page(&posting(), html).unwrap() else {
            panic!()
        };
        Form {
            posting: posting(),
            page: posting(),
            spec,
            jar: Arc::new(Jar::default()),
        }
    };
    let original = FORM.replace("maxlength=", "minlength=\"5\" maxlength=");
    let key = form(&original).review_key(&applicant()).unwrap();
    let fresh = form(&original.replace("session-token", "fresh"));
    assert_eq!(fresh.letter_bounds(), Some((5, 32)));
    let unchanged = fresh.reviewed_applicant(applicant(), &key, None).unwrap();
    assert_eq!(unchanged.letter, applicant().letter);
    let edit = "New letter 📝";
    let changed = fresh
        .reviewed_applicant(applicant(), &key, Some(edit))
        .unwrap();
    let fields = fresh.spec.values(&changed).unwrap();
    assert!(fields.contains(&("cover_letter", edit, None)));
    assert!(fields.contains(&("csrf", "fresh", None)));
    for invalid in ["", "1234", "12345\0", &"📝".repeat(17)] {
        assert!(
            fresh
                .reviewed_applicant(applicant(), &key, Some(invalid))
                .is_err()
        );
    }
    let other = form(&original.replace("/jobs/42/apply", "/other"));
    assert!(
        other
            .reviewed_applicant(applicant(), &key, Some(edit))
            .is_err()
    );
    let without = form(&FORM.replace("cover_letter", "other_field"));
    let mut plain = applicant();
    plain.letter.clear();
    let plain_key = without.review_key(&plain).unwrap();
    assert!(
        without
            .reviewed_applicant(plain, &plain_key, Some(edit))
            .is_err()
    );
}

#[test]
fn text_form_uses_saved_resume_and_page_token_only() {
    let parse::Page::Form(spec) = parse::page(&posting(), FORM).unwrap() else {
        panic!()
    };
    assert_eq!(
        spec.action.as_str(),
        "https://careers.example.org/jobs/42/apply"
    );
    assert!(!spec.multipart);
    assert_eq!(
        spec.values(&applicant()).unwrap(),
        [
            ("csrf", "session-token", None),
            ("name", "Test Applicant", None),
            ("email", "candidate@example.org", None),
            ("candidate_cv", "Saved CV", None),
            ("cover_letter", "My letter", None),
            ("send", "apply", None)
        ]
    );
}

#[test]
fn generate_only_for_a_single_usable_letter_field_with_a_resume() {
    for (attributes, expected) in [
        ("", Some(4000)),
        ("maxlength=' 32 '", Some(32)),
        ("maxlength=5000", Some(4000)),
        ("maxlength=1", None),
        ("maxlength=0", None),
        ("minlength=4001", None),
        ("hidden", None),
        ("disabled", None),
    ] {
        let html = FORM.replace(r#"maxlength="32""#, attributes);
        let parse::Page::Form(spec) = parse::page(&posting(), &html).unwrap() else {
            panic!()
        };
        let form = Form {
            posting: posting(),
            page: posting(),
            spec,
            jar: Arc::new(Jar::default()),
        };
        let target = form.letter_target(&applicant()).unwrap();
        let limit = target.map(|target| match target {
            crate::apply_letter::Target::Website { maximum, .. } => maximum,
            _ => panic!(),
        });
        assert_eq!(limit, expected, "{attributes}");
    }
    let letter = r#"<textarea name="cover_letter" maxlength="32"></textarea>"#;
    let parse::Page::Form(spec) = parse::page(&posting(), &FORM.replace(letter, "")).unwrap()
    else {
        panic!()
    };
    assert_eq!(spec.letter_limit, None);
    for html in [
        FORM.replace(
            letter,
            &format!("{letter}<textarea name='application_letter'></textarea>"),
        ),
        FORM.replace(r#"maxlength="32""#, "required maxlength=0"),
        FORM.replace(r#"maxlength="32""#, "required maxlength=4"),
        FORM.replace(
            r#"maxlength="32""#,
            "aria-required=true minlength=33 maxlength=32",
        ),
        FORM.replace(
            r#"<textarea id="c" name="candidate_cv" required></textarea>"#,
            "",
        ),
        FORM.replace(r#"name="candidate_cv""#, "name='candidate_cv' maxlength=0"),
    ] {
        assert!(parse::page(&posting(), &html).is_err(), "{html}");
    }
}

#[test]
fn multipart_accepting_text_files_uses_only_the_selected_document() {
    let form = FORM
        .replace(
            r#"method="post""#,
            r#"method="post" enctype="multipart/form-data""#,
        )
        .replace(
            r#"<textarea id="c" name="candidate_cv" required></textarea>"#,
            r#"<input type="file" id="c" name="cv" accept=".pdf,.txt" required>"#,
        );
    let parse::Page::Form(spec) = parse::page(&posting(), &form).unwrap() else {
        panic!()
    };
    assert_eq!(spec.letter_limit, Some(32));
    assert!(
        spec.multipart
            && spec.values(&applicant()).unwrap().contains(&(
                "cv",
                "Saved CV",
                Some(parse::FileType::Text)
            ))
    );
    assert!(parse::page(&posting(), &form.replace(".pdf,.txt", ".pdf")).is_err());
}

#[test]
fn neither_unsupported_questions_nor_challenges_are_submitted() {
    for addition in [
        r#"<input type="checkbox" name="terms" required>"#,
        r#"<select name="visa" required></select>"#,
        r#"<textarea name="question" aria-required="true"></textarea>"#,
        r#"<script src="/captcha.js"></script>"#,
        r#"<input type="password">"#,
        r#"<input name="captcha_response">"#,
        r#"<button formaction="/alternate">Save</button>"#,
        r#"<input name="email">"#,
    ] {
        assert!(
            parse::page(
                &posting(),
                &FORM.replace("</form>", &format!("{addition}</form>"))
            )
            .is_err(),
            "{addition}"
        );
    }
    for changed in [
        FORM.replace("jobs/42/apply", "/other.example.org"),
        FORM.replace("method=\"post\"", "method=\"GET\""),
        FORM.replace("<form ", "<form onsubmit=\"send(event)\" "),
        FORM.replace("<form ", "<base href=\"https://other.example.org/\"><form "),
        FORM.repeat(2),
    ] {
        assert!(parse::page(&posting(), &changed).is_err());
    }
    let mut data = applicant();
    data.letter = "x".repeat(33);
    let parse::Page::Form(spec) = parse::page(&posting(), FORM).unwrap() else {
        panic!()
    };
    assert!(spec.values(&data).is_err());
}

#[test]
fn only_an_unambiguous_same_origin_apply_link_can_be_followed() {
    let apply = r#"<a href="/jobs/42/response">Откликнуться</a>"#;
    let parse::Page::Link(link) = parse::page(&posting(), &apply.repeat(2)).unwrap() else {
        panic!()
    };
    assert_eq!(link.path(), "/jobs/42/response");
    for html in [
        r#"<a href="https://other.example.org">Apply</a>"#,
        r#"<a href="/list">Careers</a>"#,
        r#"<a href="/jobs/1">Apply</a><a href="/jobs/2">Apply</a>"#,
    ] {
        assert!(parse::page(&posting(), html).is_err());
    }
}

#[test]
fn requires_explicit_positive_receipt_and_no_application_form() {
    assert!(parse::confirmed(
        "<main><h2>Мы получили ваш отклик!</h2></main>"
    ));
    assert!(parse::confirmed("<h1>Thank you for applying.</h1>"));
    for body in [
        "<h1>Спасибо!</h1>",
        "<p>Your application has not been submitted.</p>",
        "<div hidden><h1>Application submitted</h1></div>",
        "<script>Спасибо за отклик</script>",
        &format!("<h1>Thank you for applying</h1>{FORM}"),
    ] {
        assert!(!parse::confirmed(body), "{body}");
    }
}

#[test]
fn hidden_forms_and_links_never_receive_an_application() {
    for html in [
        format!("<section hidden>{FORM}</section>"),
        "<div aria-hidden=true><a href='/jobs/42/apply'>Apply now</a></div>".into(),
        format!("<div style='display: none'>{FORM}</div>"),
        FORM.replace("name=\"email\" required", "name=\"email\" required hidden"),
    ] {
        assert!(parse::page(&posting(), &html).is_err());
    }
}

#[tokio::test]
async fn submits_one_form_to_a_fixture_and_classifies_the_receipt() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    for (content, sent, extension) in [
        ("<h1>Application received.</h1>", true, None),
        ("<h1>Спасибо за отклик!</h1>", true, Some("txt")),
        ("<h1>Application submitted!</h1>", true, Some("docx")),
        ("<h1>Please check your email.</h1>", false, None),
    ] {
        // Only the isolated test bypasses public HTTPS discovery. Production always uses
        // client(), including validated DNS and disabled redirects/retries.
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = Url::parse(&format!(
            "http://{}/jobs/42/apply",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = BufReader::new(&stream);
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                assert!(request.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                headers.push_str(&line);
            }
            assert!(headers.starts_with("POST /jobs/42/apply HTTP/1.1"));
            let size: usize = headers
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    key.eq_ignore_ascii_case("Content-Length")
                        .then(|| value.trim().parse().unwrap())
                })
                .unwrap();
            let mut bytes = vec![0; size];
            request.read_exact(&mut bytes).unwrap();
            let body = String::from_utf8_lossy(&bytes);
            if let Some(extension) = extension {
                assert!(headers.contains("multipart/form-data; boundary="));
                assert!(body.contains(&format!("filename=\"resume.{extension}\"")));
                if extension == "docx" {
                    assert!(body.contains("PK") && body.contains("word/document.xml"));
                } else {
                    assert!(body.contains("Saved CV"));
                }
                assert!(body.contains("candidate@example.org"));
            } else {
                assert!(headers.contains("application/x-www-form-urlencoded"));
                assert!(
                    body.contains("candidate_cv=Saved+CV")
                        && body.contains("email=candidate%40example.org")
                );
            }
            assert!(body.contains("session-token") && !body.contains("newsletter"));
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}",content.len()).unwrap();
        });
        let html = if let Some(extension) = extension {
            FORM.replace(
                "method=\"post\"",
                "method=\"post\" enctype=\"multipart/form-data\"",
            )
            .replace(
                r#"<textarea id="c" name="candidate_cv" required></textarea>"#,
                &format!(r#"<input type="file" name="resume" accept=".{extension}">"#),
            )
        } else {
            FORM.to_string()
        };
        let parse::Page::Form(mut spec) = parse::page(&posting(), &html).unwrap() else {
            panic!()
        };
        spec.action = url.clone();
        let form = Form {
            posting: url.clone(),
            page: url,
            spec,
            jar: Arc::new(Jar::default()),
        };
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let outcome = form.post(client, &applicant()).await;
        server.join().unwrap();
        assert!(matches!(
            (outcome, sent),
            (Outcome::Sent, true) | (Outcome::Uncertain(_), false)
        ));
    }
}
