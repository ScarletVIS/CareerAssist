# CareerAssist

English · [Русский](README.ru.md)

Which project should you mention when a job posting asks for Rust? CareerAssist matches the skills a role requires to examples from your work history. Pick a case for your résumé, then revisit what you did and what changed before the interview. Your first report runs on your computer without an AI provider.

[Download CareerAssist for Windows, macOS or Linux](https://github.com/ScarletVIS/CareerAssist/releases/latest)

In the fictional Backend Engineer example, the candidate has evidence for two of three required skill groups. The Rust entry links to a case about moving event retries to a separate worker. Over one quarter, the share of manual recoveries fell from 8% to 2%. Kafka appears only in their profile.

To explore the example, open the file on GitHub, select **Download raw file**, and open the saved HTML in your browser. [Sample report in Russian](examples/brief.html)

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
5. Open **Interview → HR screening** from a vacancy or application. Type notes or paste a transcript and save it locally. **Analyze with AI** sends the text, vacancy title, and company to the configured provider for a summary, questions, agreements, feedback on your answers, and next steps.

On Linux, **Call recording** in HR screening uses `ffmpeg` and `pactl` (from `pulseaudio-utils` on Ubuntu and Debian). It captures the microphone and all audio sent to the default output through PulseAudio or PipeWire's PulseAudio service. Tell the other participants before starting. **Stop and save recording** keeps the WAV in the application. You can transcribe or export it after restarting CareerAssist.

Open **Settings → Interview transcription** and select **Install Whisper**. CareerAssist downloads the runtime and the multilingual `base` model to its local profile. Transcription works offline after installation. Use **Manual setup** to select an existing `whisper-cli` and `.bin` model. Leave the executable path blank if `whisper-cli` is already on your `PATH`. The transcript appears in the screening editor for review and saving. Export WAV files separately for transfer. The JSON backup includes saved screening text and analysis. [Whisper.cpp releases](https://github.com/ggml-org/whisper.cpp/releases)

In **Settings → Appearance**, choose the interface language and a light, dark, or system theme. CareerAssist remembers these choices on this device.

With a system tray available, closing the window keeps CareerAssist in the tray and scheduled searches continue. Open the tray icon’s context menu and choose **Open** to restore the window or **Close** to quit the app. On Linux, this requires a desktop panel that supports StatusNotifierItem. If the tray is unavailable, closing the window quits the app.

In **Vacancies**, switch between **List** and **Cards**. Search and filters work in both views, and CareerAssist remembers the last selected view. Select a skill badge to filter the results by that skill.

### Profile, job fit, and backups

- **Home** shows your collection, scheduled sources, queued jobs, and applications by status. The weekly summary below covers the last seven calendar days. Select a role to open the corresponding application in the tracker.
- **Profile** stores your name, professional headline, experience, job preferences, target roles and levels, contacts, languages and certificates, and education. Open **Profile → General résumé** and select **Compose general résumé** to draft one from your profile. You can include selected cases, edit the text, and save a version.
- **Reading by section.** Hover over a mark to the left of a document to preview a section or click to jump to it. Use A− and A+ to adjust the font size. In a draft, select **Edit** to change the original text and **Read** to return to the formatted view.
- **CV import** is available from Profile and Experience. Choose a searchable PDF, DOCX, TXT, or Markdown file up to 5 MB, or paste the text. **Analyze CV** sends the displayed text to the configured AI provider. Review the proposed fields, edit them, and select what to save. The import fills blank profile fields and adds skills, workplaces, projects, cases, and achievements to their respective sections. For a scan, extract the text first and paste it into the import dialog.
- **Add experience with AI.** Open AI chat in the sidebar and describe your work in your own words. AI can ask about your role, actions, or results and draft experience records. Review and edit those records, then select what to save.
- **Ready to apply.** Under **Applications → Ready to apply**, review jobs ranked by fit, edit the tailored résumé and cover letter, copy them or save DOCX files. **Apply** opens the posting and immediately marks the application in your tracker. Complete submission on the employer’s site.
- **Gmail replies.** Under **Settings → Gmail**, select **Sign in with Google**, choose an account in your browser and allow read access to Gmail. CareerAssist checks incoming headers every ten minutes and marks matching applications as having a reply. Use **Applications → Gmail** to check for replies manually. Sign-in requires a build with a [configured Google client](docs/blueprints/components.md#ответы-из-gmail).
- **Automatic applications.** In **Applications → Automatic applications**, choose **Employer websites**, an active hh.ru search and a saved general résumé, set your contact details and daily limit, then review and enable submissions. While the app is running, it checks employer forms linked from new postings and logs each outcome. For jobs that accept applications only on hh.ru, the log opens the official application page in your browser.
- **Telegram applications.** Set a public channel, text filter, and interval in **Scheduled search**. In **Applications → Automatic applications**, choose **Telegram** and connect your personal account. Select the channel, a saved general résumé and a daily limit, then review and enable submissions. You can pause each channel independently and filter the shared activity log by channel. While the app is running, it sends the résumé as a TXT document to the personal contact explicitly listed for applications in matching posts.
- **Job fit** uses your profile and case skills, experience, languages, location and work arrangement, compensation, and seniority. Enter experience in months and use gross pay, currency, and pay period for compensation comparisons. The report takes your city and preferred work arrangement from your profile.
- **JSON import** accepts jobAssist v2 [vacancy](examples/vacancy.json) and [experience](examples/experience.json) files. Review the records and skills before importing. Workplaces and projects are imported as cases. The desktop report uses required skills. Experience requirements, alternatives, and preferred skills appear in the preview for you to review. Exact duplicates are skipped.
- **Backups** export your collection to a portable JSON file. Check the record counts before restoring a backup, which replaces the entire local collection, including your profile, preferences, applications, history, document versions, vacancy chats, and catalog links. To add records to your current collection, use the jobAssist import.

CareerAssist stores its SQLite database in the operating system's user data directory. On Linux it is at `${XDG_DATA_HOME:-~/.local/share}/app.careerassist.desktop/careerassist.sqlite3`. Desktop 0.5 automatically migrates databases from desktop 0.1–0.4. Use a backup to move your collection to another device and keep it with your personal documents, since it includes AI chat history.

## Find and import vacancies

Under **Vacancies**, use **Show** to switch between active, archived and all vacancies. After 30 days, vacancies move to the archive. Favorites and tracked applications stay active. The archive preserves the posting and its history. For older entries without a saved date, the 30 days start when you upgrade.

Open **Vacancies → + → Paste text or a link**. Paste one or more job postings, separated by a line containing `---`. The first line supplies the title, and `Company:`, `Skills:`, and `URL:` fill their corresponding fields. You can also paste or open JobSpy CSV with the columns `title,company,description,job_url,skills`. Paste up to 100 vacancies and 1 MiB at a time.

To load an individual posting, select its source and paste its HTTPS URL. This works for hh.ru, LinkedIn, GeekJob, getmatch, Talanto, Greenhouse, Lever, Ashby, and public Telegram posts.

If LinkedIn limits requests, select LinkedIn and open **Paste a LinkedIn posting**. Paste the vacancy link and the copied posting text. If the card is already in the preview, you can paste the description there.

Review the title, company, description, and skills in the preview. Deselect unwanted entries and click **Save selected**. You can fill in missing skills later. Reimporting the same URL preserves local edits. For entries without URLs, duplicates are detected by matching the confirmed fields. The report retains the description and source URL after restart.

### Scheduled searches

Open **Scheduled search → Add source**. For hh.ru, LinkedIn, GeekJob, getmatch, and Talanto, enter keywords or a public search URL. Leave the Talanto query blank to get recent public jobs. Locked postings are skipped. For Telegram, enter a public channel URL and an optional text filter. Intervals range from 30 minutes to 7 days for job boards and from 5 minutes to 7 days for Telegram. The local database stores source settings and collected postings.

For Greenhouse, Lever, and Ashby, enter a company job board URL or select **Search the company directory**. Add a separate source for each platform. An optional text filter such as `Rust` matches the job title, description, or location.

Directory search is off by default. CareerAssist fetches [ats-directory from GitHub](https://github.com/moonie0201/ats-directory) on the first directory check. Each check visits up to 10 companies on the selected platform and stops when it reaches the shared limit for new jobs. The next check resumes where it left off, even after a restart.

CareerAssist checks active sources while the app is open. Talanto, Greenhouse, Lever, and Ashby postings appear in **New vacancies** with their descriptions even when AI is disconnected. **Pause** lets the current check finish and skips future checks. **Stop** cancels the current check and disables the schedule. **Run now** runs a one-off check even if the source is paused, subject to the source's request limits.

CareerAssist sends posting text to your configured AI provider, extracts skills and terms, and adds vacancies to the collection automatically. For Telegram, automatic analysis is configured per channel. If the configured AI provider returns an error, postings stay in the local queue until a later check. Existing schedules keep their settings and queues. When moving the collection through JSON backup, recreate job board schedules on the destination profile.

**Import from feeds** opens We Work Remotely, Himalayas, and your saved public RSS, Atom, and JobPosting URLs.

### jobAssist catalog

1. In **Vacancies → JobAssist catalog**, enter your site's API address and your account email. Homefolio uses `https://api.homeassistjob.com/api/v2`. Request a code and enter it from your email. You can switch sections and stay signed in until you sign out, close the app, or the token expires. Reports and documents are available without a site account.
2. Select **View vacancy** to check the description, source, and required skills. Add any missing skill and select **Add to my vacancies**. For multiple pages, select **Import from all pages** and confirm your selection. Import vacancies with no recognized required skills individually. Previously imported vacancies retain local edits.
3. To share a vacancy, open **Share vacancies**, select the local records, check the titles, companies, and source URLs, then edit the descriptions and select **Publish selected**. The records become visible to users of that site's shared catalog. jobAssist may analyze the descriptions. Editing and unpublishing shared vacancies and sharing cases are planned.
4. If the connection drops after publishing, check the catalog. You can link an existing catalog entry to your local record by its ID. If you cannot find the entry, you can explicitly confirm a retry. [Catalog sharing (in Russian)](docs/blueprints/sharing.md)

### Reposts and filters

Use **Company** to narrow your collection alongside other filters. You can search long lists and scroll to load more options.

Open a vacancy to see **Publication history**. A recognized repost adds evidence to the timeline while keeping the original position, edits and application status. “First seen” marks when CareerAssist discovered a link with no publication date. Scanning the same link again adds no entry unless the source supplies a new publication day. History covers known observations only. Reposts alone cannot establish whether a vacancy is genuine.

## Optional AI assistance

Open **Settings → AI connection** to choose a provider for vacancy chats and document edits. Select **Test connection** to send a sample message. CareerAssist remembers the provider and model names and keeps the Claude key until you close the app.

| Provider | Setup | Where the text is processed |
|---|---|---|
| Codex | Install the official Codex CLI (tested with 0.170.0), choose **Sign in with ChatGPT**, and complete sign-in in your browser. To disconnect or switch accounts, select **Sign out of Codex**. If the app cannot find the CLI, set the process environment variable `CAREERASSIST_CODEX_BIN` to the absolute path of the executable (`codex.exe` on Windows). [Codex authentication](https://developers.openai.com/codex/auth/) | OpenAI, under your account. Codex uses a separate profile in the CareerAssist data directory. |
| Claude | Enter an Anthropic Console workspace API key and a model ID available to that workspace. The workspace is billed for API use. [Anthropic authentication](https://platform.claude.com/docs/en/api/overview) | Anthropic, through the Messages API. API billing is separate from a Claude.ai subscription. |
| Ollama | Start Ollama on this computer, download a model with a command such as `ollama pull llama3.2:3b`, and enter its name from `ollama list`. Use a server version that supports the `:local` source selector. [Ollama setup](https://docs.ollama.com/quickstart) | The local server at `127.0.0.1:11434`. Once the model is downloaded, you can work offline. |

Open a general résumé draft or a draft for a vacancy. Choose **Improve with AI** in reading mode or **Suggest an edit with AI** in the editor. Both buttons send the current draft and a short editing instruction to your configured provider. Review the suggestion, select **Apply to draft** if you want to use it, and save a version. Collection backups omit provider credentials.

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

Build on the target OS with stable Rust and Cargo. On Ubuntu or Debian, install the Tauri system dependencies, including WebKitGTK 4.1 and `libayatana-appindicator3-dev` for the tray. On Windows, install Microsoft C++ Build Tools with **Desktop development with C++**, the Windows SDK, Rust MSVC x64, and WebView2 Runtime. On macOS, run `xcode-select --install` for the Xcode Command Line Tools. The app bundles SQLite. [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)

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

GitHub Actions runs checks on pushes, on pull request creation and updates, and on manual dispatch. [CI jobs and local equivalents (in Russian)](docs/blueprints/testing.md) · [Product research and roadmap (in Russian)](docs/product.md)

Licensed under the [MIT License](LICENSE).
