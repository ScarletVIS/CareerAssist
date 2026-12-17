pub(crate) mod details;
mod pages;

use crate::{
    boards::{Listing, network},
    search_limits::Queues,
};
use dom_query::Document;
use std::collections::BTreeMap;

const INVALID_LINK: &str = "Введите публичную ссылку t.me на канал или сообщение. / Enter a public t.me channel or message link.";
const INVALID_CHANNEL: &str = "Введите ссылку на публичный канал Telegram или его @имя. / Enter a public Telegram channel URL or its @handle.";
const NO_MESSAGES: &str = "В публичном предпросмотре нет доступных текстовых сообщений. / No text messages are available in the public preview.";

#[derive(Debug, PartialEq)]
struct Target {
    channel: String,
    post: Option<u32>,
}

impl Target {
    fn parse(input: &str) -> Result<Self, String> {
        let input = input.trim();
        let path = input
            .strip_prefix("https://t.me/")
            .or_else(|| input.strip_prefix("t.me/"))
            .ok_or(INVALID_LINK)?;
        let path = path.strip_prefix("s/").unwrap_or(path);
        let path = path.strip_suffix('/').unwrap_or(path);
        let (channel, post) = match path.split_once('/') {
            Some((channel, value)) => (channel, Some(post_id(value).ok_or(INVALID_LINK)?)),
            None => (path, None),
        };
        if !(5..=32).contains(&channel.len())
            || !channel.as_bytes()[0].is_ascii_alphabetic()
            || !channel
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return Err(INVALID_LINK.to_owned());
        }
        Ok(Self {
            channel: channel.to_ascii_lowercase(),
            post,
        })
    }

    fn preview_url(&self) -> String {
        match self.post {
            Some(post) => format!("https://t.me/{}/{post}?embed=1", self.channel),
            None => format!("https://t.me/s/{}", self.channel),
        }
    }
}

fn post_id(id: &str) -> Option<u32> {
    if !id.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    id.parse().ok().filter(|&id| id > 0)
}

pub(crate) fn channel_name(input: &str) -> Result<String, String> {
    let input = input.trim();
    let target = if input.contains('/') {
        Target::parse(input)
    } else {
        Target::parse(&format!(
            "t.me/{}",
            input.strip_prefix('@').unwrap_or(input)
        ))
    };
    match target {
        Ok(Target {
            channel,
            post: None,
        }) => Ok(channel),
        _ => Err(INVALID_CHANNEL.into()),
    }
}

pub(crate) fn canonical_public_post(input: &str) -> Option<String> {
    let target = Target::parse(input).ok()?;
    Some(format!("https://t.me/{}/{}", target.channel, target.post?))
}

fn parse_messages(html: &str, target: &Target) -> Result<Vec<Listing>, String> {
    let document = Document::from(html);
    document
        .select("script, style, template, [hidden]")
        .remove();
    let mut messages = BTreeMap::new();
    for message in document.select(".tgme_widget_message[data-post]").iter() {
        let identifier = message.attr_or("data-post", "");
        let Some((channel, raw_id)) = identifier.split_once('/') else {
            continue;
        };
        let Some(id) = post_id(raw_id) else { continue };
        if !channel.eq_ignore_ascii_case(&target.channel)
            || target.post.is_some_and(|post| post != id)
        {
            continue;
        }
        let text = message.select_single(".tgme_widget_message_text");
        details::annotate_links(&text);
        crate::telegram_apply::annotate_links(&text);
        let body = text.formatted_text();
        let description = body.trim();
        let Some(title) = description.lines().next() else {
            continue;
        };
        messages.insert(
            id,
            Listing {
                title: title.chars().take(160).collect(),
                company: String::new(),
                skills: Vec::new(),
                description: description.to_owned(),
                url: format!("https://t.me/{}/{id}", target.channel),
                application_url: None,
                published_at: message
                    .select_single(".tgme_widget_message_date time[datetime], time.time[datetime]")
                    .attr("datetime")
                    .and_then(|value| crate::store::publications::date(&value)),
                metadata: None,
            },
        );
    }
    if messages.is_empty() {
        return Err(NO_MESSAGES.to_owned());
    }
    Ok(messages.into_values().rev().take(100).collect())
}

#[tauri::command]
pub(crate) async fn telegram_vacancies(
    app: tauri::AppHandle,
    queues: tauri::State<'_, Queues>,
    input: String,
    filter: Option<String>,
) -> Result<Vec<Listing>, String> {
    let target = Target::parse(&input)?;
    if let Some(deadline) = queues.telegram_deadline() {
        let minutes = ((deadline - crate::linkedin_searches::now()).max(1) as u64).div_ceil(60);
        return Err(format!(
            "Telegram ограничил запросы. Повторите через {minutes} мин. / Telegram rate limit. Retry in {minutes} min."
        ));
    }
    let _permit = queues
        .fetch(crate::store::scheduled_sources::Provider::Telegram, true)
        .await;
    let mut posts = fetch(&queues, &target).await?;
    drop(_permit);
    if let Some(filter) = filter {
        let term = filter.trim().to_lowercase();
        posts.retain(|post| {
            details::visible_text(&post.description)
                .to_lowercase()
                .contains(&term)
        });
    }
    // Stop at the batch deadline and return all original posts, including
    // those whose detail page was unavailable or not reached in time.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(25), async {
        for post in &mut posts {
            details::enrich(&app, post, true).await;
        }
    })
    .await;
    Ok(posts)
}

pub(crate) async fn channel_vacancies(
    queues: &Queues,
    channel: &str,
) -> Result<Vec<Listing>, String> {
    let channel = channel_name(channel)?;
    fetch(
        queues,
        &Target {
            channel,
            post: None,
        },
    )
    .await
}

async fn fetch(queues: &Queues, target: &Target) -> Result<Vec<Listing>, String> {
    let response = network::request(&target.preview_url()).await?;
    let retry = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok());
    if let Some(until) = crate::source_requests::cooldown(
        response.status(),
        retry,
        crate::linkedin_searches::now(),
        crate::source_requests::schedule_jitter(),
    ) {
        queues.block_telegram(until);
    }
    let bytes = network::checked_bytes(response).await?;
    let html = std::str::from_utf8(&bytes).map_err(
        |_| "Страница Telegram имеет неверную кодировку. / The Telegram page is not valid UTF-8.",
    )?;
    parse_messages(html, target)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<html><body>
      <article class="tgme_widget_message" data-post="Example_Jobs/42">
        <a class="tgme_widget_message_date"><time datetime="2026-12-11T23:30:00-03:00">23:30</time></a>
        <div class="tgme_widget_message_text"><b>QA &amp; Dev</b><br>Test role <i>in a team</i>.<script>invisible</script></div>
      </article>
      <article class="tgme_widget_message" data-post="example_jobs/43">
        <div class="tgme_widget_message_text">Another job<br><span hidden>hidden</span>Apply here.</div>
      </article>
      <article class="tgme_widget_message" data-post="another_owner/42">
        <div class="tgme_widget_message_text">Foreign title.</div>
      </article>
      <article class="tgme_widget_message" data-post="example_jobs/44"><div class="tgme_widget_message_photo"></div></article>
      <article class="tgme_widget_message" data-post="example_jobs/oops"><div class="tgme_widget_message_text">Invalid ID</div></article>
      </body></html>"#;

    #[test]
    fn only_public_channel_and_post_paths_construct_requests() {
        for (input, url) in [
            (
                "https://t.me/s/Example_Jobs/",
                "https://t.me/s/example_jobs",
            ),
            (
                "t.me/Example_Jobs/42",
                "https://t.me/example_jobs/42?embed=1",
            ),
            (
                "https://t.me/s/Example_Jobs/42",
                "https://t.me/example_jobs/42?embed=1",
            ),
        ] {
            assert_eq!(Target::parse(input).unwrap().preview_url(), url);
        }
        for invalid in [
            "https://t.me.evil.example/jobsboard",
            "https://t.me@jobs.example/post",
            "https://t.me:443/example_jobs",
            "https://t.me/+invite",
            "https://t.me/c/123/45",
            "https://t.me/example_jobs/0",
            "https://t.me/example_jobs/+123",
            "https://t.me/example_jobs/1/2",
            "https://t.me/example_jobs/../other",
            "https://t.me/example_jobs?before=40",
            "https://t.me/s/12345",
            "https://t.me/a%2Fbcd",
        ] {
            assert!(Target::parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn saved_channels_use_the_same_handle_for_links_and_usernames() {
        for input in [
            "https://t.me/s/Example_Jobs/",
            "https://t.me/Example_Jobs",
            "@Example_Jobs",
            " example_jobs ",
        ] {
            assert_eq!(channel_name(input).unwrap(), "example_jobs");
        }
        for input in ["https://t.me/example_jobs/42", "t.me/+invite", "@12345"] {
            assert!(channel_name(input).is_err(), "{input}");
        }
    }

    #[test]
    fn public_messages_keep_owner_permalink_visible_text_and_newest_first() {
        let channel = Target::parse("https://t.me/s/example_jobs").unwrap();
        let listings = parse_messages(PAGE, &channel).unwrap();
        assert_eq!(listings.len(), 2);
        assert_eq!(listings[0].title, "Another job");
        assert_eq!(listings[0].description, "Another job\nApply here.");
        assert_eq!(listings[1].url, "https://t.me/example_jobs/42");
        assert_eq!(listings[1].published_at.as_deref(), Some("2026-12-11"));
        assert!(listings[0].published_at.is_none());
        assert_eq!(listings[1].description, "QA & Dev\nTest role in a team.");
        assert!(listings[1].skills.is_empty());
        assert!(listings[1].company.is_empty());
    }

    #[test]
    fn single_post_never_substitutes_a_different_message() {
        let post = Target::parse("https://t.me/example_jobs/42").unwrap();
        let listings = parse_messages(PAGE, &post).unwrap();
        assert_eq!(listings.len(), 1);
        assert_eq!(listings[0].title, "QA & Dev");
        let missing = Target::parse("https://t.me/example_jobs/45").unwrap();
        assert!(parse_messages(PAGE, &missing).is_err());
        assert!(parse_messages("<html>unavailable</html>", &post).is_err());
    }
}
