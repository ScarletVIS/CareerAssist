<p align="center">
  <img src="src-tauri/icons/icon.png" width="72" alt="">
</p>
<h1 align="center">CareerAssist</h1>
<p align="center">
  <strong>English</strong> · <a href="README.ru.md">Русский</a>
</p>
<p align="center">
  <a href="https://github.com/ScarletVIS/CareerAssist/releases/latest"><strong>Download for Windows, macOS or Linux</strong></a> ·
  <a href="docs/guide.md">User guide</a> ·
  <a href="#build-from-source">Build from source</a>
</p>

CareerAssist is a desktop app for managing your job search. It matches job requirements to **examples from your own work**, so you can choose what to put in a résumé and what to talk about in an interview. Each application keeps the job posting, the résumé you sent and your next follow-up together.

Your collection lives on your computer. You can compare jobs, draft applications and track replies without an account or an AI provider.

**30-second demo** · [Home screen](docs/screenshots/home-en.png) · [Sample report](docs/screenshots/sample-en.png)

![How to review the match report for a job, tailor your résumé and track the application in CareerAssist.](docs/screenshots/demo-en.gif)

## Install

Open the [latest release](https://github.com/ScarletVIS/CareerAssist/releases/latest) and choose an installer under **Assets**.

| Platform | File | Installation |
| --- | --- | --- |
| Windows x64 | `*-setup.exe` | Run the installer. |
| macOS · Apple Silicon or Intel | `.dmg` | Drag CareerAssist into Applications. |
| Ubuntu or Debian amd64 | `.deb` | Open the file in your package installer. |

CareerAssist starts in dark mode. To switch themes, go to **Settings → General → Appearance**. If the app opens in Russian, go to **Настройки → Общие → Интерфейс → Язык интерфейса** and choose **English**. See the [installation guide](docs/guide.md#install-the-desktop-app) for updates, test builds and security warnings on first launch.

## Try the sample report

Choose **Getting started → Open a sample report**. In this example, a data analyst used a SQL query and an Excel template to cut weekly reporting from **two hours to 20 minutes**. Select the case title next to SQL or Excel to see how they did it. Python still needs an example.

![Sample report for a data analyst. SQL and Excel link to the same case, covering two of three required skills.](docs/screenshots/sample-en.png)

### Prepare your first application

1. In **Getting started**, choose **Add a case**. Describe a task, your contribution and the result. Tag the skills you used.
2. Choose **Add a job** or **From text or a link**. Check the required skills and use the same skill names as in your case.
3. Choose **Open report**. Follow a matching example to review it before an interview. **Vacancies → Recommendations** shows which skills still need examples across several jobs.
4. In the job’s **Documents** tab, choose **Tailor résumé** or **Write application message**. Review the selected cases, choose **Compose text** and save a version.
5. After you apply, mark the version you sent. In **Applications**, set the next action and its due date.

## Search and track

| Compare vacancies | Plan follow-ups |
| --- | --- |
| [![Vacancy cards with salary ranges, matching skills, application status and profile fit scores](docs/screenshots/jobs-en.png)](docs/screenshots/jobs-en.png) | [![Application tracker with tasks grouped by due date and the next action for a selected job](docs/screenshots/tracker-en.png)](docs/screenshots/tracker-en.png) |
| Filter by company, skill, work arrangement or fit. Open a job to see its publication history. | Pick an application to revisit your documents, record a reply or prepare for an interview. |

- **[Scheduled searches](docs/guide.md#scheduled-searches)** collect jobs while the app is running. Sources include LinkedIn, hh.ru, GeekJob, getmatch, Talanto, Himalayas, Greenhouse, Lever, Ashby and public Telegram channels.
- **[Interview notes](docs/guide.md#interviews)** stay with the job. On Linux you can record a call with the participants’ consent and transcribe it locally with Whisper.
- **[Gmail](docs/guide.md#track-replies-and-deadlines)** can match incoming email headers to applications. **[Automatic applications](docs/guide.md#automatic-applications)** can send a résumé through supported employer forms or Telegram once you enable them and set a daily limit.

## Data and optional AI

CareerAssist stores your collection in a local SQLite database. [Export a JSON backup](docs/guide.md#backups) before moving devices. **Restoring replaces the current collection and deletes saved call recordings.** Export recordings separately as WAV files first.

[Connect an AI provider](docs/guide.md#optional-ai-assistance) to import a CV, edit a draft, discuss a posting or analyze an interview. Ollama runs locally. Codex and Claude send the relevant text to OpenAI and Anthropic respectively. Some scheduled searches can also send job descriptions for analysis.

## Command-line demo

Install stable Rust and Cargo, then run these commands from the repository root. The CLI uses a separate Backend Engineer example and produces reports in Russian.

```sh
cargo run --locked -- demo
cargo run --locked -- demo report.html
```

Open `report.html` in a browser. Choose a new filename on subsequent runs. For your own report, start with [experience.json](examples/experience.json), [vacancy.json](examples/vacancy.json) and the [input guide](docs/guide.md#generate-a-report-from-your-own-data).

## Build from source

The desktop app uses Tauri 2 and shares its Rust matching logic with the CLI. Install the [platform prerequisites](docs/guide.md#build-from-source), then run from the repository root.

```sh
cargo install tauri-cli --version "=2.12.6" --locked
cargo tauri dev
```

On Linux, to run with a copy of your current data, quit CareerAssist completely, including the tray icon, and run `bash scripts/dev-with-profile.sh`. The script creates the copy under `~/.cache` and removes it along with any local changes when the command exits. Connected accounts remain active, so actions on external services can affect real data.

[Packaging](docs/guide.md#build-from-source) · [Tests and development](docs/guide.md#development) · [Architecture (Russian)](docs/blueprints/architecture.md) · [MIT License](LICENSE)
