use super::*;

#[test]
fn code_verification_only_accepts_the_access_token_of_an_authenticated_user() {
    assert_eq!(
        access_token(
            br#"{"result":"authenticated","accessToken":"access","refreshToken":"refresh"}"#
        )
        .unwrap(),
        "access"
    );
    for result in ["registration_required", "deletion_scheduled", "unknown"] {
        let body = json!({"result":result,"accessToken":"unused","registrationToken":"unused"});
        assert!(access_token(&serde_json::to_vec(&body).unwrap()).is_err());
    }
    assert!(access_token(br#"{"result":"authenticated","refreshToken":"refresh"}"#).is_err());
    assert!(access_token(b"<html>login</html>").is_err());
}

#[test]
fn site_produces_one_origin_and_bearer_goes_only_in_headers() {
    assert_eq!(
        normalized_site("https://EXAMPLE.test:443/api/v2/").unwrap(),
        "https://example.test"
    );
    for local in [
        "http://127.0.0.1:7000",
        "http://[::1]:7000",
        "http://localhost",
    ] {
        assert_eq!(normalized_site(local).unwrap(), local);
    }
    for bad in [
        "http://public.example",
        "http://localhost.example",
        "file:///tmp",
        "https://user:key@site.example",
        "https://site.example/path",
        "https://site.example/?token=value",
        "https://site.example/#fragment",
        "https://site.example\\path",
    ] {
        assert!(normalized_site(bad).is_err(), "{bad}");
    }
    let req = vacancy_post("https://example.test/api/v2", "sample-token")
        .unwrap()
        .build()
        .unwrap();
    assert_eq!(req.url().as_str(), "https://example.test/api/v2/vacancies");
    assert_eq!(req.headers()["authorization"], "Bearer sample-token");
    assert!(req.headers()["authorization"].is_sensitive());
    assert!(vacancy_post("https://example.test", "bad\ntoken").is_err());
}

#[test]
fn real_page_shape_filters_hidden_private_and_preserves_server_pagination() {
    let public = json!({
        "id":42,"title":"Engineer","company":null,"url":null,"description":"Description",
        "isPrivate":false,"isHidden":false,"analysis":{"status":"done","skills":[
            {"name":"SQL","skillId":1,"required":true},
            {"name":"PHP","skillId":2,"required":false},
            {"name":"Ruby","skillId":3,"required":true,"anyOf":7}
        ]}
    });
    let mut data = json!({"data":[{"isPrivate":true}, public, {"isHidden":true}],
                           "pagination":{"currentPage":2,"lastPage":4,"total":77}});
    let page = read_page(&serde_json::to_vec(&data).unwrap(), 2).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].skills, ["SQL"]);
    assert_eq!(page.items[0].company, "");
    assert_eq!((page.page, page.last_page), (2, 4));
    data["data"][1]["isPrivate"] = Value::Null;
    assert!(read_page(&serde_json::to_vec(&data).unwrap(), 2).is_err());
    data["data"] = json!([{"isPrivate":true}]);
    let empty = read_page(&serde_json::to_vec(&data).unwrap(), 2).unwrap();
    assert!(empty.items.is_empty());
    assert_eq!(empty.last_page, 4);
}

#[test]
fn public_vacancy_without_finished_analysis_is_still_visible() {
    let raw = json!({"id":5,"title":"Platform","description":"Design and support",
        "company":"Example","url":null,"analysis":{"status":"pending","skills":[]},
        "isPrivate":false,"isHidden":false});
    let entry = public_entry(raw).unwrap().unwrap();
    assert_eq!(entry.id, 5);
    assert!(entry.skills.is_empty());
}

#[test]
fn previously_private_detail_is_never_imported() {
    let private = json!({"id":3,"title":"formerly public","isPrivate":true,"isHidden":false});
    assert!(public_entry(private).unwrap().is_none());
    assert!(public_entry(json!({"id":3,"title":"status omitted"})).is_err());
}

#[test]
fn only_the_authors_public_receipt_may_be_hidden_and_it_never_enters_the_feed() {
    let mut receipt = json!({"data":{"id":42,"title":"Engineer","company":"Demo",
        "description":"Build tools","isPrivate":false,"isHidden":true,"isMine":true}});
    let bytes = serde_json::to_vec(&receipt).unwrap();
    assert_eq!(publication_receipt(&bytes).unwrap().id, 42);
    assert!(read_detail(&bytes).is_err());
    receipt["data"]["isMine"] = json!(false);
    assert!(publication_receipt(&serde_json::to_vec(&receipt).unwrap()).is_err());
    receipt["data"]["isMine"] = json!(true);
    receipt["data"]["isPrivate"] = json!(true);
    assert!(publication_receipt(&serde_json::to_vec(&receipt).unwrap()).is_err());
}
