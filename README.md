# CareerAssist

English · [Русский](README.ru.md)

CareerAssist is a local desktop app for managing your job search and preparing for interviews. Match job requirements to examples from your work history, draft a tailored résumé or application message, and track each application and follow-up.

[Sample report (in Russian)](examples/brief.html) · [Product research and roadmap (in Russian)](docs/product.md)

## Install the desktop app

CareerAssist supports Windows x64, macOS on Apple Silicon and Intel, and Ubuntu/Debian amd64. Check [GitHub Releases](https://github.com/ScarletVIS/CareerAssist/releases) for a stable installer. When a successful run is available in [CareerAssist CI](https://github.com/ScarletVIS/CareerAssist/actions/workflows/ci.yml), you can download a test build for your OS from its **Artifacts** section. Unzip it before opening the installer. You can also [build from source](#build-from-source).

| System | CI artifact | Installation |
|---|---|---|
| Windows x64 | `careerassist-windows-x64` | Run `*-setup.exe` and follow the NSIS installer. |
| macOS on Apple Silicon or Intel | `careerassist-macos-universal` | Open the `.dmg` and drag CareerAssist into Applications. The same disk image works on both architectures. |
| Ubuntu/Debian amd64 | `careerassist-linux-amd64` | Open the `.deb` in your package installer. |

CI builds are unsigned on Windows and ship without an Apple Developer ID signature or notarization on macOS. Windows may show a SmartScreen warning, and macOS may block the app on first launch. [Windows signing](https://v2.tauri.app/distribute/sign/windows/) · [macOS signing and notarization](https://v2.tauri.app/distribute/sign/macos/)

To upgrade from 0.6.0 or earlier, install a release package with a configured update channel over your existing installation. Later, when CareerAssist offers an update, select **View update** to read the release notes, then choose **Defer this version** or **Install…**. Save open drafts before confirming. To check manually, select **Check for updates** at the top of the window. [Update setup and installation (in Russian)](docs/blueprints/updates.md)

## Get started

1. Open **Experience** to record workplaces, projects, cases, and achievements. Describe what you did and the outcome in each case. Link projects to workplaces and cases to projects, and select the skills you used.
2. Open **Vacancies**, add a role and its required skills, and select **Open report**. The report shows which requirements have concrete examples and which skills are listed only in your profile.
3. Open **Documents** on the vacancy and select **Tailor résumé** or **Write application message**. Review the suggested cases, keep at least one, and select **Compose text**. Drafts are assembled locally from your own material. After you send an application, mark the version you sent.
4. In **Applications**, set a status, a next action, and a due date. The app keeps the application history and sent versions, and the navigation shows actions due today or overdue while the app is open.

In **Settings → Appearance**, choose the interface language and a light, dark, or system theme. CareerAssist remembers these choices on this device.

In **Vacancies**, switch between **List** and **Cards**. Search and filters work in both views, and CareerAssist remembers the last selected view. Select a skill badge to filter the results by that skill.

### Profile, job fit, and backups

- **Profile** stores your name, professional headline, experience, job preferences, target roles and levels, contacts, languages and certificates, and education. Open **Profile → General résumé** and select **Compose general résumé** to draft one from your profile. You can include selected cases, edit the text, and save a version.
- **CV import** is available from Profile and Experience. Choose a searchable PDF, DOCX, TXT, or Markdown file up to 5 MB, or paste the text. **Analyze CV** sends the displayed text to the configured AI provider. Review the proposed fields, edit them, and select what to save. The import fills blank profile fields and adds skills, workplaces, projects, cases, and achievements to their respective sections. For a scan, extract the text first and paste it into the import dialog.
- **Add experience with AI** from Profile or Experience. Describe your work in your own words. The configured provider can ask about your role, actions, or results and draft experience records. Review and edit those records, then select what to save.
- **Job fit** uses your profile and case skills, experience, languages, location and work arrangement, compensation, and seniority. Enter experience in months and use gross pay, currency, and pay period for compensation comparisons. The report takes your city and preferred work arrangement from your profile.
- **JSON import** accepts jobAssist v2 [vacancy](examples/vacancy.json) and [experience](examples/experience.json) files. Review the records and skills before importing. Workplaces and projects are imported as cases. The desktop report uses required skills. Experience requirements, alternatives, and preferred skills appear in the preview for you to review. Exact duplicates are skipped.
- **Backups** export your collection to a portable JSON file. Check the record counts before restoring a backup, which replaces the entire local collection, including your profile, preferences, applications, history, document versions, vacancy chats, and catalog links. To add records to your current collection, use the jobAssist import.

CareerAssist stores its SQLite database in the operating system's user data directory. On Linux it is at `${XDG_DATA_HOME:-~/.local/share}/app.careerassist.desktop/careerassist.sqlite3`. Desktop 0.5 automatically migrates databases from desktop 0.1–0.4. Use a backup to move your collection to another device and keep it with your personal documents, since it includes AI chat history.

## Find and import vacancies

Open **Vacancies → Paste and find vacancies**. Paste one or more job postings, separated by a line containing `---`. The first line supplies the title, and `Company:`, `Skills:`, and `URL:` fill their corresponding fields. You can also paste or open JobSpy CSV with the columns `title,company,description,job_url,skills`. Paste up to 100 vacancies and 1 MiB at a time.

| Source | What to enter |
|---|---|
| hh.ru | Enter keywords or a link to a search or posting. Provide the contact email for the hh.ru app developer and a token if required. Search results contain excerpts. Individual postings include the full description and skills. |
| Telegram | Enter a public channel URL such as `https://t.me/s/channel` or a post URL. Pick vacancies from recent available text posts. You can filter by text before loading the preview. |
| LinkedIn | Enter keywords or a LinkedIn Jobs search URL with a `keywords` parameter and set a maximum of 1–100 results. The app searches public LinkedIn pages directly without a token. The public results may contain fewer vacancies than requested. Some postings may lack descriptions. |
| GeekJob and getmatch | Leave the field blank for recent vacancies, or enter keywords, a job search URL, or an individual posting URL. CareerAssist reads public data from both sites without an account. |
| Greenhouse, Lever, and Ashby | Enter the HTTPS URL of a company job board or an individual posting. You can filter a board by job title. |
| We Work Remotely and Himalayas | Choose a feed and result count. Use title keywords to narrow the results by role. [We Work Remotely](https://weworkremotely.com/remote-job-rss-feed) · [Himalayas](https://himalayas.app/docs/remote-jobs-rss) |
| Custom source | Enter up to 10 public HTTPS URLs, one per line. Use direct URLs for RSS, Atom, or HTML with JSON-LD `JobPosting` markup. CareerAssist saves named sources on this device. For other sites, paste the posting text. |

For getmatch keyword searches, CareerAssist checks up to ten result pages. Use a filtered getmatch catalog URL to narrow the results.

Review the title, company, description, and skills in the preview. Deselect unwanted entries and click **Save selected**. You can fill in missing skills later. Reimporting the same URL preserves local edits. For entries without URLs, duplicates are detected by matching the confirmed fields. The report retains the description and source URL after restart.

### Scheduled searches

Choose **hh.ru**, **LinkedIn**, **GeekJob**, or **getmatch** and open **Scheduled searches**. Save a query with an interval from 30 minutes to 7 days and a limit of 1–100 vacancies per check.

CareerAssist checks for new vacancies while the app is running. Select **Check now** to run a saved search immediately if the source is available. Open **Review vacancies** to save or dismiss selected postings. Schedules and queues for hh.ru, LinkedIn, GeekJob, and getmatch stay in the local database. When moving the collection through JSON backup, recreate these schedules on the destination profile.

For an hh.ru schedule, enter the hh.ru application developer's email. If the API requires a token, enter it for the current session or set the `CAREERASSIST_HH_TOKEN` environment variable before launching CareerAssist. A token entered in the schedule form stays in memory until the app exits. When a source limits requests, CareerAssist pauses requests to that source and keeps any results already available for review.

Add a public Telegram channel under **Vacancies → Telegram channels** to start the first check. The channel card shows import progress. With an AI provider configured, CareerAssist extracts skills and known terms from the posts and saves vacancies automatically. Pending posts stay local if analysis is unavailable. Set the check interval from 5 minutes to 7 days or select **Check now** to run another check immediately.

### jobAssist catalog

1. In **Vacancies → JobAssist catalog**, enter your site's API address and your account email. Homefolio uses `https://api.homeassistjob.com/api/v2`. Request a code and enter it from your email. The connection lasts while the catalog screen is open. Reports and documents are available without a site account.
2. Select **View vacancy** to check the description, source, and required skills. Add any missing skill and select **Add to my vacancies**. For multiple pages, select **Import from all pages** and confirm your selection. Import vacancies with no recognized required skills individually. Previously imported vacancies retain local edits.
3. To share a vacancy, open **Share vacancies**, select the local records, check the titles, companies, and source URLs, then edit the descriptions and select **Publish selected**. The records become visible to users of that site's shared catalog. jobAssist may analyze the descriptions. Editing and unpublishing shared vacancies and sharing cases are planned.
4. If the connection drops after publishing, check the catalog. You can link an existing catalog entry to your local record by its ID. If you cannot find the entry, you can explicitly confirm a retry. [Catalog sharing (in Russian)](docs/blueprints/sharing.md)

## Optional AI assistance

Open **Settings → AI connection** to choose a provider for vacancy chats and document edits. Select **Test connection** to send a sample message. CareerAssist remembers the provider and model names and keeps the Claude key until you close the app.

| Provider | Setup | Where the text is processed |
|---|---|---|
| Codex | Install the official Codex CLI (tested with 0.170.0), choose **Sign in with ChatGPT**, and complete sign-in in your browser. To disconnect or switch accounts, select **Sign out of Codex**. If the app cannot find the CLI, set the process environment variable `CAREERASSIST_CODEX_BIN` to the absolute path of the executable (`codex.exe` on Windows). [Codex authentication](https://developers.openai.com/codex/auth/) | OpenAI, under your account. Codex uses a separate profile in the CareerAssist data directory. |
| Claude | Enter an Anthropic Console workspace API key and a model ID available to that workspace. The workspace is billed for API use. [Anthropic authentication](https://platform.claude.com/docs/en/api/overview) | Anthropic, through the Messages API. API billing is separate from a Claude.ai subscription. |
| Ollama | Start Ollama on this computer, download a model with a command such as `ollama pull llama3.2:3b`, and enter its name from `ollama list`. Use a server version that supports the `:local` source selector. [Ollama setup](https://docs.ollama.com/quickstart) | The local server at `127.0.0.1:11434`. Once the model is downloaded, you can work offline. |

Open **Documents** on a vacancy and compose a draft. Expand **Suggest an edit with AI** beneath the editor. When you request an edit, the app sends the text visible in the editor and a short editing instruction. Review the suggestion, select **Apply to draft** if you want to use it, and save a version. Collection backups omit provider credentials.

To ask about a role, open **Vacancy chat** on the vacancy and choose a provider. You can preview the description before sending. Each request includes the title, company, skills, up to 12,000 characters of the job description, your question, and up to 32 recent messages within a 48,000-character history limit. The chat is stored locally per vacancy. **Clear history** removes it from the current database after confirmation.

## Command-line quickstart

Use stable Rust and Cargo. Cargo downloads dependencies on the first build, and the compiled CLI works offline. Text and HTML reports from the CLI are in Russian. The demo uses a fictional Backend Engineer vacancy.

```sh
cargo run --locked -- demo
cargo run --locked -- demo report.html
```

Open `report.html` in a browser and select the case title next to a requirement to see the supporting details. Use the browser's print dialog to print or save a PDF. Each report is written to a new file.

### Generate a report from your own data

1. Copy [experience.json](examples/experience.json) and [vacancy.json](examples/vacancy.json) into `private/` and replace the examples with your data. You can also save the jobAssist response bodies for `GET /api/v2/experience` and `GET /api/v2/vacancies/{id}` from your browser's Network tab. The CLI accepts both plain objects and responses with a `data` wrapper.
2. Include `skills`, `workExperiences`, `projects`, and `cases` in your experience file. Use `[]` for empty collections. The `skillIds` on a case, project, or workplace reference `skills[].skill.id`. Use the same skill catalog in both files.
3. Include a title, an `analysis.status` of `done`, and the `analysis.skills` array in the vacancy file. Each skill needs `skillId` and `required`. An identical `anyOf` number groups alternatives. If the vacancy specifies an experience requirement, the report displays it alongside experience from your profile.

```sh
cargo run --locked -- report private/experience.json private/vacancy.json private/brief.html
```

A requirement has an example when a related case, project, or workplace is recorded. If the skill only appears in your profile, the report marks it accordingly. The summary counts required groups with an example and excludes pay, proficiency, whether you meet the experience requirement, and hiring odds.

## Build from source

Build on the target OS with stable Rust and Cargo. On Linux, install the Tauri system dependencies, including WebKitGTK 4.1. On Windows, install Microsoft C++ Build Tools with **Desktop development with C++**, the Windows SDK, Rust MSVC x64, and WebView2 Runtime. On macOS, run `xcode-select --install` for the Xcode Command Line Tools. The app bundles SQLite. [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)

From the repository root, install the same Tauri CLI version as CI and launch the development window.

```sh
cargo install tauri-cli --version "=2.12.6" --locked
cargo tauri dev
```

| Build OS | Package command | Output |
|---|---|---|
| Linux amd64 | `python3 scripts/build-deb.py` | `target/release/bundle/deb/*.deb` |
| Windows x64 | `cargo tauri build --target x86_64-pc-windows-msvc --bundles nsis -- --locked` | `target/x86_64-pc-windows-msvc/release/bundle/nsis/*-setup.exe` |
| macOS | Run `rustup target add aarch64-apple-darwin x86_64-apple-darwin`, then `cargo tauri build --target universal-apple-darwin --bundles dmg -- --locked` | `target/universal-apple-darwin/release/bundle/dmg/*.dmg` |

On Linux, you can run the desktop binary from the build tree with `./target/release/careerassist-desktop`.

## Development

The jobAssist v2 input models are in `src/model.rs`, the matching rules are in `src/brief.rs`, and the text and HTML renderers are in `src/render.rs`. You can reproduce the demo with `careerassist demo` after running `cargo install --path . --locked`. When contributing matching rules, add a fictional experience and requirement pair with the expected outcome. [Project instructions (in Russian)](AGENTS.md) · [Project handoff (in Russian)](docs/handoff.md)

```sh
cargo fmt --all --check
cargo test --workspace --locked
cargo clippy --workspace --locked --all-targets -- -D warnings
node --test tests/ui/*.test.mjs
```

GitHub Actions runs checks on pushes, on pull request creation and updates, and on manual dispatch. [CI jobs and local equivalents (in Russian)](docs/blueprints/testing.md)

Licensed under the [MIT License](LICENSE).
