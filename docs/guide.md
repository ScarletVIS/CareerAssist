# CareerAssist user guide

[Back to README](../README.md) · English · [Русский](guide.ru.md)

- **First steps** · [Install and update](#install-the-desktop-app) · [First report](#get-started) · [Profile and fit](#profile-and-job-fit)
- **Job search** · [Import](#find-and-import-vacancies) · [Schedules](#scheduled-searches) · [Vacancy exchange](#vacancy-exchange) · [Reposts and filters](#reposts-and-filters)
- **Follow-up** · [Applications](#applications) · [Interviews](#interviews)
- **Settings and data** · [AI providers](#optional-ai-assistance) · [Backups](#backups)
- **From the terminal** · [CLI demo](#command-line-quickstart) · [Your own data](#generate-a-report-from-your-own-data) · [Build](#build-from-source) · [Development](#development)

## Install the desktop app

Open the [latest release](https://github.com/ScarletVIS/CareerAssist/releases/latest) and download the installer for your system under **Assets**. For a test build, sign in to GitHub, open a successful [CareerAssist CI run](https://github.com/ScarletVIS/CareerAssist/actions/workflows/ci.yml), download the matching package from **Artifacts** and unzip it. You can also [build from source](#build-from-source).

| System | CI artifact | Installation |
|---|---|---|
| Windows x64 | `careerassist-windows-x64` | Run `*-setup.exe` and follow the NSIS installer. |
| macOS on Apple Silicon or Intel | `careerassist-macos-universal` | Open the `.dmg` and drag CareerAssist into Applications. The same disk image works on both architectures. |
| Ubuntu/Debian amd64 | `careerassist-linux-amd64` | Open the `.deb` in your package installer. |

CI builds are unsigned on Windows and ship without an Apple Developer ID signature or notarization on macOS. Windows may show a SmartScreen warning, and macOS may block the app on first launch. [Windows signing](https://v2.tauri.app/distribute/sign/windows/) · [macOS signing and notarization](https://v2.tauri.app/distribute/sign/macos/)

If your build has no update channel, including versions 0.6.0 and earlier, install a package from GitHub Releases over the existing installation. Open **Notifications** in the sidebar. Available updates stay pinned at the top. Select **View update** to read the release notes, then choose **Defer this version** or **Install…**. Save open drafts before confirming. To check manually, select **Settings → General → Check for updates**. [Update setup and installation (in Russian)](blueprints/updates.md)

CareerAssist uses the dark theme by default. In **Settings → General → Appearance**, you can switch to the light theme, follow your system theme or change the interface language. CareerAssist remembers these choices on this device.

With a system tray available, closing the window keeps CareerAssist in the tray and scheduled searches continue. Open the tray icon’s context menu and choose **Open** to restore the window or **Close** to quit the app. On Linux, this requires a desktop panel that supports StatusNotifierItem. If the tray is unavailable, closing the window quits the app.

## Get started

Choose **Getting started → Open a sample report**. A fictional data analyst used SQL and Excel to cut a weekly reporting task from two hours to 20 minutes. Follow either skill to see the case. The third requirement, Python, still needs an example. You can try this without an account or an AI provider.

To create a report with your own data, return to **Getting started**.

1. Select **Add a case**. Describe one task, what you did and the outcome. Choose the skills you used. You can also record workplaces, projects and achievements in **Experience** and link the case to a project.
2. Select **Add a job**. Enter the role and its required skills. Reuse the skill names from your case.
3. Select **Open report**. For an existing vacancy, open its **Report** tab. The report separates requirements backed by examples from skills listed only in your profile.

## Profile and job fit

- **Profile** stores your name, professional headline, experience, job preferences, target roles and levels, contacts, languages and certificates, and education. Open **Profile → General résumé** and select **Compose general résumé** to draft one from your profile. You can include selected cases, edit the text, and save a version.
- **Job fit** uses your profile and case skills, experience, languages, location and work arrangement, compensation, and seniority. Enter experience in months. CareerAssist compares pay only when both amounts use the same currency and pay period and are either both gross or both net. The report takes your city and preferred work arrangement from your profile.
- **Recommendations.** Open **Vacancies → Recommendations** to compare your favorites or, if there are none, the whole collection. Use **Select vacancies** to change the selection. Switch between the list and cards and choose **No examples** to see which skills need a case.

### Import experience

- **CV import** is available from Profile and Experience. Choose a searchable PDF, DOCX, TXT, or Markdown file up to 5 MB, or paste the text. **Analyze CV** sends the displayed text to the configured AI provider. Review the proposed fields, edit them, and select what to save. The import fills blank profile fields and adds skills, workplaces, projects, cases, and achievements to their respective sections. For a scan, extract the text first and paste it into the import dialog.
- **Add experience with AI.** Choose **Add experience** in AI chat and describe your work in your own words. AI can ask about your role, actions, or results and draft experience records. Review and edit those records, then select what to save.
- **JSON import** accepts jobAssist v2 [vacancy](../examples/vacancy.json) and [experience](../examples/experience.json) files. Review the records and skills before importing. Workplaces and projects are imported as cases. The desktop report uses required skills. Experience requirements, alternatives, and preferred skills appear in the preview for you to review. Exact duplicates are skipped.

## Find and import vacancies

In **Vacancies**, switch between **List** and **Cards**. Search and filters work in both views, and CareerAssist remembers the last selected view. Select a skill badge to filter the results by that skill.

Under **Vacancies**, use **Show** to switch between active, archived and all vacancies. After 30 days, vacancies move to the archive. Favorites and tracked applications stay active. The archive preserves the posting and its history. For older entries without a saved date, the 30 days start when you upgrade.

Open **Vacancies → + → Paste text or a link**. Paste one or more job postings, separated by a line containing `---`. The first line supplies the title, and `Company:`, `Skills:`, and `URL:` fill their corresponding fields. You can also paste or open JobSpy CSV with the columns `title,company,description,job_url,skills`. Paste up to 100 vacancies and 1 MiB at a time.

To load an individual posting, select its source and paste its HTTPS URL. This works for hh.ru, LinkedIn, GeekJob, getmatch, Talanto, Himalayas, Greenhouse, Lever, Ashby, and public Telegram posts.

To search **Himalayas**, enter keywords or paste a URL such as `https://himalayas.app/jobs?q=rust&country=CA`. Leave the field empty or use the [jobs page](https://himalayas.app/jobs) to see recent posts. Set a limit of 1 to 100, click **Search for jobs** and review the results. Click **Open on Himalayas** to view the original posting in your browser.

For a posting on an employer’s site, select **Company website**, paste the direct HTTPS link and click **Load vacancy**. Check the fields in the preview. If the page requires sign-in or loads its description with JavaScript, open **Paste vacancy text**, paste the title and description, then click **Preview pasted vacancy**. The vacancy keeps its original link.

For a **LinkedIn** search, enter keywords or paste a search URL containing `keywords`. Set a limit of 1–100 and click **Load vacancies**. Select the jobs you want to review. Use **Load selected descriptions** to fill missing descriptions or **Load description** on an individual card. Requests are at least one minute apart. You can stop after the current job, review the results, and resume with the remaining cards.

If LinkedIn limits requests, select LinkedIn and open **Paste a LinkedIn posting**. Paste the vacancy link and the copied posting text. If the card is already in the preview, you can paste the description there.

Review the title, company, description, and skills in the preview. Deselect unwanted entries and click **Save selected**. You can fill in missing skills later. Reimporting the same URL preserves local edits. For entries without URLs, duplicates are detected by matching the confirmed fields. The report retains the description and source URL after restart.

For a one-time import, open **Scheduled search → Channel directory → Feeds**. Choose We Work Remotely, Himalayas, or **Custom feed**. You can enter up to 10 public HTTPS URLs for RSS, Atom, or JobPosting, one per line, and save individual links by name. Click **Show vacancies**, review the results and click **Save selected**. AI analysis is optional.

### Scheduled searches

Open **Scheduled search → Channel directory**. Find a source by name or choose **Sites**. Set your criteria on the right and click **Enable scheduled search**. For hh.ru, GeekJob, getmatch, and Talanto, enter keywords or a public search URL. Leave the Talanto query blank to get recent public jobs. Locked postings are skipped. To add a channel by URL, choose **Telegram → Custom channel** and enter its public URL and an optional text filter. Intervals range from 30 minutes to 7 days for job boards and from 5 minutes to 7 days for Telegram. The local database stores source settings and collected postings.

For recurring searches, choose **Sites → Himalayas** and enter the same query as for a manual search. Individual posting URLs are available for one-time imports only. In line with [Himalayas’ terms](https://himalayas.app/api), CareerAssist excludes these postings from publication on jobAssist.

In **Scheduled search → Channel directory → Telegram**, browse categories or search by channel name or @handle. Select individual channels or all results. You can [review example posts](telegram-directory.md) without joining channels.

To search across the directory, open **Getting started → Complete profile**. Save a professional headline, desired roles or skills. Choose **Suggest filter with AI** to share those fields with the configured provider and preview one filter for all new channels. You can also enter phrases manually. For example, `PHP | Laravel | Symfony` matches posts containing any of these terms. Review the list and choose **Enable scheduled search**. Existing schedules stay unchanged. AI analysis processes all matching posts in batches and may incur provider charges. Turn it off to keep posts in the local queue. Automatic applications require separate setup.

For **LinkedIn**, choose a **LinkedIn mode**. **Public search** is the default. To use your account, sign in under **Settings → Connections → Job sites → LinkedIn**, then choose **Set up search**.

- With **Search with account**, enter keywords or a search URL containing `keywords`. You can switch an existing public search to this mode in its source settings.
- For **LinkedIn recommendations**, add a separate source. No query is needed.

Set the interval and maximum jobs per check, then select **Enable scheduled search**. Checks and description downloads from the queue run without opening a browser window. If LinkedIn requests sign-in or a CAPTCHA, the source pauses. Sign in again in Settings and resume the source. Disconnecting or switching accounts also pauses these schedules. Previously collected jobs remain available.

While the app is open, CareerAssist automatically downloads missing job descriptions for all active **LinkedIn** searches. **Awaiting descriptions** shows how many remain. Requests are at least a minute apart.

If LinkedIn limits requests (HTTP 429), automatic searches and background downloads pause until the time shown on the source card. CareerAssist follows LinkedIn’s retry time, with a minimum wait of one minute. Without a valid retry time, consecutive limits trigger waits of 2, 5, 10, 20 and then 30 minutes. The wait stays at 30 minutes for further limits without a retry time. A successful search page or description download resets the count without shortening an active pause. Restarting the app preserves the queue order, the current pause and the count of consecutive limits.

If LinkedIn returns HTTP 429 while loading a description, CareerAssist moves that job behind the other jobs already waiting. After the pause, it loads the next job first, even if several searches found the same link. If that link is the only one left, CareerAssist retries it as soon as the pause ends.

Under **Companies**, choose Greenhouse, Lever, or Ashby. **Search the company directory** is selected by default. Clear it to enter a single company job board URL. Add a separate source for each platform. An optional text filter such as `Rust` matches the job title, description, or location.

CareerAssist fetches [ats-directory from GitHub](https://github.com/moonie0201/ats-directory) on the first directory check. Each check visits up to 10 companies on the selected platform and stops when it reaches the shared limit for new jobs. The next check resumes where it left off, even after a restart.

In **Settings → Performance**, choose the number of concurrent downloads (1–8) and AI analyses (1–4) and the minimum delay between Telegram request starts (100–60,000 ms). The defaults are three downloads, one analysis and a one-second delay. Saving a new limit lets in-flight requests finish. **Scheduled search → Sources** shows active and queued checks for each stage. Manual checks take priority.

When you add ten or more new Telegram channels together, CareerAssist spreads their first checks over the selected interval. For 300 channels on an hourly schedule, due times are 12 seconds apart. The scheduler checks for due work every 30 seconds. Failed Telegram downloads retry after five minutes or later if Telegram has limited requests.

CareerAssist checks active sources while the app is open. Talanto, Himalayas, Greenhouse, Lever, and Ashby postings appear in **Vacancies → Collection** with their descriptions even when AI is disconnected. **Pause** removes waiting checks, lets active work finish and skips future checks. **Stop** cancels the current check and disables the schedule. **Run now** runs a one-off check even if the source is paused, subject to the source's request limits.

When a Telegram post links directly to a vacancy, CareerAssist tries to read the public listing on Talanto or the employer’s site. During preview and before automatic analysis it appends matching details and the page URL to the post. The site receives a request from your device. If the page is private, redirects elsewhere, or the post links to several jobs, CareerAssist keeps the post text. Scheduled Talanto searches recognize the same job by its ID. For an older card with a job link, choose **Run analysis again** and optionally select **Append job details** before saving.

When automatic analysis is active, CareerAssist sends posting text to your configured AI provider, extracts skills and terms, and adds vacancies to the collection automatically. For Telegram, automatic analysis is configured per channel. If the configured AI provider returns an error, postings stay in the local queue until a later check. Existing schedules keep their settings and queues. When moving the collection through JSON backup, recreate job board schedules on the destination profile.

### Vacancy exchange

1. Open **Settings → Connections → CareerAssist** and select **Sign in to CareerAssist**. Sign in or register at **homeassistjob.com** in your browser and confirm the connection. Keep your recovery code safe. CareerAssist remembers your sign-in on this device when the system keychain is available.
2. Select **Enable vacancy exchange**. Every five minutes, CareerAssist receives new vacancies and automatically publishes eligible new results from scheduled searches on hh.ru, Greenhouse and Lever. Enable exchange only if you have permission to share the listings and they contain no personal information or contact details. Your profile, resumes, applications and notes stay on your device.

To stop exchanging vacancies and stay signed in, select **Disable vacancy exchange**. **Sign out** also ends your session. After restarting the app, enable exchange again to resume sharing. [Sharing details in Russian](blueprints/sharing.md)

### Reposts and filters

Use **Company** to narrow your collection alongside other filters. You can search long lists and scroll to load more options.

Open a vacancy to see **Publication history**. A recognized repost adds evidence to the timeline while keeping the original position, edits and application status. “First seen” marks when CareerAssist discovered a link with no publication date. Scanning the same link again adds no entry unless the source supplies a new publication day. History covers known observations only. Reposts alone cannot establish whether a vacancy is genuine.

### Application logs

Open **Settings → Logs**. Choose a **Section** or enter part of a message, operation name or error code in **Search logs**. Expand an entry to view and copy its details. Select **Refresh** to see new entries.

CareerAssist keeps the last 100 log entries on this device, including errors and warnings. If a message may contain personal data, the log shows a safe description. Once confirmed, **Clear logs** deletes entries from every section, even when a filter is active.

To review a browser setup error or warning, go to **Settings → Connections → Job sites** and select **View in logs** next to the setup result.

If Linux blocks the Chromium sandbox, setup also checks for an existing Google Chrome installation. If the switch succeeds, CareerAssist logs a single warning and uses Chrome with sandboxing enabled and separate profiles for each job site. Your personal Chrome profile stays untouched.

### Sign in to LinkedIn and browse jobs

1. Open **Settings → Connections → Job sites → LinkedIn**. If CareerAssist does not have Chromium yet, select **Install browser**. Confirm the download. CareerAssist sets up Python, installs Playwright and Chromium, and checks that the browser starts. LinkedIn and hh.ru share the installation.
2. Select **Connect LinkedIn**. Sign in on the site in the Chromium window within five minutes. Complete any verification on the site. If the window stays open after sign-in, open the feed or Jobs in the same tab. Close the window to cancel.
3. Select **Browse jobs** to open LinkedIn Jobs. To run a search, choose **Search jobs**, enter keywords or a link and select **Browse on LinkedIn**. Choose **Open in LinkedIn** in a preview or a saved vacancy to view the posting. Close Chromium when you finish browsing.
4. Enter keywords or a URL and select **Load with account** to import search results. For personal picks, select **Load recommendations**. This ignores the search field. Set a limit of 1 to 100 jobs. Chromium closes when the import finishes. Close it early to stop.
5. Review titles, employers and descriptions. Use **Load description** or **Load selected descriptions** for missing text. CareerAssist reopens LinkedIn with the same account. In this preview, AI analysis runs only when you select **Analyze selected**. Check the jobs you want and choose **Save selected**.

[LinkedIn restricts automation](https://www.linkedin.com/help/linkedin/answer/a1341543) and may require another sign-in or restrict access. **Load vacancies** and schedules set to **Public search** work without signing in. If a description is missing, copy it from the site and choose **Paste a LinkedIn posting**.

CareerAssist keeps one LinkedIn profile on this device. **Disconnect LinkedIn** removes the local profile. Saved jobs, scheduled searches and your hh.ru connection stay intact.

## Companies

Open **Companies** in the sidebar or select a company name under a job title. The directory includes saved vacancies, even archived ones. Search by company name, then by job title within a company. Select a job title to open the vacancy overview. Use **…** to edit or delete the vacancy.

## Applications

Choose **Add application**. In a long **Vacancy** list, type part of a title or company name to search all vacancies without an application. Scrolling loads up to 20 options at a time.

In **Applications → Tracker**, select a row and choose **Change status**. Pick a status, hiring stage or employer reply. Each selection updates the application and its history immediately. Nothing is sent to the employer.

Choosing **Technical interview** moves the application to **Interview** and records an invitation by default. If the employer asks a question at this stage, select **Follow-up question**. The stage stays the same. **Rejection** closes the application and records the reason. Choose **Closed** to close it without recording a rejection. To correct a mistaken reply, choose **Remove reply mark**. Earlier entries and comments remain in the history.

Expand **Next action** to edit the task, due date and comment on a recorded reply. Select **Save**. To prepare for an interview, select the job title and open the **Interview** tab. The company name opens its vacancies.

### hh.ru status and messages

Open **Settings → Connections → Job sites → hh.ru**. You can connect one account per site.

The hh.ru integration is experimental. The [hh.ru applicant agreement](https://hh.ru/account/agreement) prohibits software that mimics applicant actions. Automation may result in account restrictions. Checks stop if the site requests verification or restricts access.

1. Choose **Install browser** and confirm the download. CareerAssist installs Playwright and Chromium in its own directory. It downloads uv and a private copy of Python if needed, leaving your system Python unchanged. If you already installed Playwright and Chromium in a virtual environment, skip setup and set `CAREERASSIST_BROWSER_PYTHON` to its absolute Python path before launching CareerAssist.
2. Manual status checks are the default. Optionally enable conversation downloads and checks every ten minutes while the app runs. Opening chats may mark messages as read. Downloaded text stays in the local database without additional encryption.
3. Select **Connect hh.ru** and sign in on the website in the separate Chromium window within five minutes. Complete any verification yourself and open Applications in the same tab if needed. Close the window to cancel. Choose **Open tracker** or go to **Applications → Tracker**. Select an application to view its history and available messages. Choose **Refresh hh.ru** to check again.

Only a unique hh.ru vacancy ID links a thread to a local job. An explicit outgoing application creates a missing tracker entry dated when first seen. Existing manual statuses, next steps and deadlines stay intact. The tracker shows site statuses and conversations in the matching entry. Other threads appear in the same list with an hh.ru label.

Partial checks continue on subsequent runs. Successful reconnection replaces the old browser profile and local hh.ru history. **Disconnect hh.ru** removes both and hides entries that exist only on hh.ru. Local applications stay in the tracker. Collection backups exclude browser profiles and conversations. Reconnect after restoring a backup.

### Prepare your documents

Open **Documents** on the vacancy and select **Tailor résumé** or **Write application message**. Choose one or more cases for a résumé. For an application message, CareerAssist checks up to three cases from **Experience**, prioritizing examples that address different job requirements. Matching skills appear next to each case. You can keep a single example or change the selection manually. Review the cases and select **Compose text**. The app drafts up to 600 characters locally using your own facts. Before the examples it suggests a sentence about the work that interests you. If it cannot identify specific tasks, it refers to the advertised technologies or role. Check that the wording reflects your interests. You can edit the message before sending it. After you send an application, mark the version you sent.

- **What the résumé includes.** The header lists the role and your profile contacts, primary first. If you linked a project to a case in Experience, its name appears below the case title unless the title already matches the project name. The target employer appears in the application message. For each selected case, CareerAssist uses the problem, implementation steps and outcome from Experience. When a case lists monitoring tools and a performance gain without explaining the change, the app may omit the figures and show a hint beside the case. Add the specific change that explains the gain. You can select brief cases with missing details manually. CareerAssist skips recognizable work logs and pending tasks. Check the wording and contacts before sending. Compose a new draft to update an older document. Saved versions stay unchanged.

- **Save a PDF.** Open a draft or saved version of your general or tailored résumé. Check that the text includes your preferred contact details, then select **Save as PDF** and choose a file. The PDF contains only the selected résumé. You can search and copy its text.

- **Reading by section.** Hover over a mark to the left of a document to preview a section or click to jump to it. Use A− and A+ to adjust the font size. In a draft, select **Edit** to change the original text and **Read** to return to the formatted view.

### Track replies and deadlines

In **Applications**, set a status, a next action, and a due date. The app keeps the application history and sent versions, and the navigation shows actions due today or overdue while the app is open.

- **Home** shows your collection, scheduled sources, queued jobs, and applications by status. The weekly summary below covers the last seven calendar days. Select a role to open the corresponding application in the tracker.
- **Gmail replies.** Under **Settings → Connections → Gmail**, select **Sign in with Google**, choose an account in your browser and allow read access to Gmail. CareerAssist checks headers every ten minutes and marks matching applications as having a reply. It skips message bodies and attachments. Use **Applications → Gmail** to check for replies manually. Sign-in requires a build with a [configured Google client](blueprints/components.md#ответы-из-gmail).

### Automatic applications

**Try your rules without sending.** Open **Applications → Automatic applications** and choose **Start test mode**. This applies to all rules and clears pending jobs and approvals. Submissions already in progress may finish. Choose **Gmail and websites**, select sources and delivery methods, then choose **Test this rule**. Testing this rule requires no Gmail sign-in, AI or résumé. Wait for new scheduled search results and check the summary and activity log. The test identifies addresses and links without filling out forms. **End test mode** pauses every rule. Tested jobs will not be submitted automatically later.

**Gmail and websites** handles jobs from Telegram, GeekJob, getmatch and Talanto. The selected sources share a daily limit and interval. Approval is on by default. To enable email, choose **Send via Gmail → Allow sending through Gmail** and grant access in Google. This account also checks for replies. CareerAssist attaches a DOCX résumé only when a posting explicitly invites applications at a specific email address.

For employer forms, enter one allowed site per line, such as `https://careers.example.org`. An empty list requires approval for every form. With a list in place, other sites are skipped. Open links for manual applications from the log. Ambiguous destinations are skipped. Saving changes or pausing this rule cancels its pending jobs and approvals.

**hh.ru and Telegram direct messages send automatically by default.** To review each application first, select **Wait for approval before sending** and save your settings separately for hh.ru and Telegram.

Saving either of these two rules includes all active hh.ru searches or all active Telegram channels. You can enable a rule before creating schedules. New and resumed schedules join the active rule automatically. Updating the app preserves each rule’s previous selection.

1. Open **Applications → Automatic applications**. Choose **hh.ru**, **Telegram** or **Gmail and websites** on the left. The combined activity log appears below the sources. Choose **Manage scheduled search** to change your schedules.
2. On the right, set the minimum skill match, required skills and exclusions. Use the arrow keys to pick a suggestion and press Enter. To add your own text, press Escape to dismiss suggestions, then Enter. All required skills must match. A single excluded phrase skips the job. Open **How filters and timing work** to see how the app scores jobs without a skills list.
3. Set the minimum interval between applications to 0–10,080 minutes. Zero means no extra delay. Each source has its own interval and daily limit. For example, after a submission from one Telegram channel, the interval applies to all Telegram channels.
4. Open **Résumé and delivery**. Check your general résumé, daily limit, contact details, connections and AI provider. New rules default to your latest saved general résumé.
5. Choose **Enable automatic submissions** or **Save changes**. Keep CareerAssist running. To pause one source, select it and choose **Pause submissions**.

**Review before sending.** CareerAssist shows an in-app notification when an application is ready. Under **Awaiting approval**, choose **Review**. Check the recipient, résumé and job posting. Edit the cover letter or Telegram résumé caption in **Message**. If the employer’s form has no cover letter field, the employer receives only your résumé and contact details.

**Undo edits** restores the last saved text. To finish later, choose **Save and close** or press Esc. Your edits survive a restart. You can also choose **Send** right away to save and send the displayed text without another AI request. **Skip** removes the application from the queue without sending it.

Clearing **Wait for approval before sending** and saving the changes empties the queue for that source. CareerAssist discards pending previews and unprocessed jobs without sending them. New applications go out automatically except for forms that still require approval.

**How AI is used.** Your AI provider writes a separate letter for each matching job using your profile headline, About me text, desired roles, skills and the job requirements. Sharing cases is off by default. **Match cases from Experience** lets the provider receive up to three relevant cases, including their titles, actions, results and matching skills. Requests may incur charges. If you change providers, confirm the new provider in your automatic application settings. If generation fails, the app skips the application and logs the reason.

- **hh.ru**. CareerAssist checks employer forms linked from new postings. It uses your profile name and primary email, falling back to the first email if none is marked primary. If there is no cover letter field, CareerAssist sends only your résumé and contact details. It skips forms that cannot accept a résumé without calling AI. For jobs that accept applications only on hh.ru, the log opens the official application page in your browser.
- **Telegram**. Connect your personal account. CareerAssist sends the résumé as a TXT document to the personal contact explicitly listed for applications in matching posts. It skips posts asking for no résumé without calling AI.

For Telegram, open **Résumé and delivery → Connect a Telegram account** and save the setup script. Run `python3 telegram-account.py setup` on Linux or macOS, or `py -3 telegram-account.py setup` on Windows, from the download folder. Use Python 3.9 or later and your own [Telegram API ID and hash](https://my.telegram.org/apps). Follow the sign-in prompts in the terminal, then check the connection in CareerAssist. To sign out, run the same command with `logout` in place of `setup`.

## Interviews

Open **Interview → Rehearsal** on a vacancy or application. Pick a mode and choose **Start rehearsal** or send your own message. In strict mode, choose **Final review** when you finish. Each vacancy has its own chat history. The AI provider receives the vacancy and conversation text. Select **Profile and experience** to include your profile, search preferences, work history and cases.

On Linux, select **Record** to use the microphone with `ffmpeg`, `pactl` and PulseAudio or PipeWire-Pulse. Pause and resume as needed. Choose **Done**, listen back, correct the transcript and select **Send**. Local Whisper transcribes up to 10 minutes of speech. Without Whisper, type the transcript yourself. Audio stays on your device.

Select **Save to map** below a review. Open **Answer map** to search topics, switch between short and detailed answers or retry a question. Chats and maps remain available after restarting and transfer with your backup. Restoring the collection deletes voice recordings.

Open **Interview** on a vacancy or application. With an [AI provider](#optional-ai-assistance) connected, you can prepare two sets of questions in either order.

- Under **Experience**, choose **Generate questions with AI**. Review the drafts based on your cases and the vacancy, and fill in any missing details.
- Under **Stack and architecture**, enter optional topics such as indexing, data integrity, transactions, locking and Laravel. Choose **Generate technical questions**. The provider receives the vacancy and your topics. Try answering in your own words before opening **Suggested answer**.

Each completed set is saved automatically. If there is no application yet, a planned one will appear in the tracker. Select **Save answers** after editing your answers or applying a clarification. You can reopen saved questions and suggestions after restarting the app without an AI connection.

The list shows each question and its answer status. Select **Focus mode** for a larger editor. Choose **All questions** to switch questions or press **Esc** to go back. The speaking time estimate assumes 125 words per minute.

On Linux with local Whisper configured, select the **microphone** to record your answer. The same button changes to **Stop**. When you stop or reach ten minutes, Whisper transcribes your speech. CareerAssist automatically saves the audio and original transcript on your device and appends the text to your draft. Select **Save answers** to keep edits to the draft.

Below the answer, select a take, play it and use the slider to seek. **Transcript** shows the original words even after you edit the answer. Deleting a recording leaves your draft and other takes intact. If transcription or saving fails, you can play the clip and retry before leaving the editor.

Open **Speech delivery** on a take. The app locally estimates average pace, counts pauses of at least half a second within the answer and highlights potential fillers in the original transcript. Select a timestamp to hear the transition between phrases. Up to five of the longest pauses are available. Timing estimates may be unavailable for short or noisy clips.

Choose **Analyze delivery with AI** for advice on your next take. Your selected provider receives speech metrics and the original transcript (up to 20,000 characters). Audio stays on your device. Transcription may miss repetitions, so check the suggestions against the recording. The latest successful analysis is saved with the take and deleted with it.

In either section, select **Review answer with AI**. The provider receives the vacancy, the selected question and your answer. For experience questions, it also receives linked cases and applied clarifications. **Answer review** shows mistakes with explanations, missing details and likely follow-up questions. Select a highlighted quote to find it in your answer.

A successful review automatically saves the current answer and feedback. Edits to other answers remain drafts. Feedback opens next to the answer or below it in narrow windows. When you edit the answer, the open review stays visible and is marked as covering the previous version. Select **Show review** to reopen saved feedback. Request another review for the new version.

Under **Likely follow-up questions**, select a question, enter up to 2,000 characters and choose **Review answer with AI**. The model sees the earlier questions and answers in that branch, reviews your latest reply and suggests more questions on the topic. Choose **Back one step** to explore another branch or **Previous questions and answers** to read the conversation.

Each main question supports up to 32 replies across all branches. Reviewed replies are read-only and you can continue the conversation after restarting. Unsubmitted drafts stay in the current window until reviewed. Reviewing an unchanged main answer preserves completed branches. Saving or reviewing an edited main answer removes those branches.

Open **Interview → HR screening** from a vacancy or application. Type notes or paste a transcript and choose **Save transcript** to keep it locally. **Analyze with AI** sends the text, vacancy title, and company to the configured provider for a summary, questions, agreements, feedback on your answers, and next steps.

Open **Settings → AI and transcription → Call recording** on Linux, or select **Set up recording** if you cannot start a recording. CareerAssist checks the recording tools and audio devices automatically. On Ubuntu and Debian with `pkexec`, select **Install recording tools** to install the missing packages. Your system may ask for an administrator password. If the installer is unavailable, use the system package manager and select **Check again**.

On Linux, **Record the call** in HR screening uses `ffmpeg` and `pactl` (from `pulseaudio-utils` on Ubuntu and Debian). It captures the microphone and all audio sent to the default output through PulseAudio or PipeWire's PulseAudio service. Tell the other participants before starting. **Stop and save recording** keeps the WAV in the application. You can transcribe or export it after restarting CareerAssist.

Open **Settings → AI and transcription → Interview transcription** and select **Install Whisper**. CareerAssist downloads the runtime and the multilingual `base` model to its local profile. Transcription works offline after installation. Use the fields on the same card to select an existing `whisper-cli` and `.bin` model. Leave the executable path blank if `whisper-cli` is already on your `PATH`. The transcript appears in the screening editor for review and saving. Export WAV files separately for transfer. The JSON backup includes saved screening text and analysis. [Whisper.cpp releases](https://github.com/ggml-org/whisper.cpp/releases)

## Optional AI assistance

Open **Settings → AI and transcription → AI connection** to choose a provider for chats and document edits. Select **Test connection** to send a sample message. CareerAssist remembers the provider and model names and keeps the Claude key until you close the app.

**Token usage** shows input and output tokens for today and the last seven local calendar days. Each bar compares one day with the busiest day in that period. Select **Refresh** after background job analysis to see the latest totals. Tracking starts with your first request in a version that supports it. Totals include usage reported by providers for CareerAssist requests, including connection tests. A warning appears if any counts are missing. Local Whisper transcription uses no AI provider tokens.

| Provider | Setup | Where the text is processed |
|---|---|---|
| Codex | Install the official Codex CLI (tested with 0.170.0), choose **Sign in with ChatGPT**, and complete sign-in in your browser. To disconnect or switch accounts, select **Sign out of Codex**. If the app cannot find the CLI, set the process environment variable `CAREERASSIST_CODEX_BIN` to the absolute path of the executable (`codex.exe` on Windows). [Codex authentication](https://developers.openai.com/codex/auth/) | OpenAI, under your account. Codex uses a separate profile in the CareerAssist data directory. |
| Claude Code | Install the current native [Claude Code](https://code.claude.com/docs/en/quickstart) CLI, choose **Sign in with Claude Code** and finish in your browser. Leave the model blank or enter a name such as `sonnet`. Set `CAREERASSIST_CLAUDE_BIN` to the absolute executable path for a custom installation. Sign out in the same section. | Anthropic through your installed Claude Code CLI with a separate CareerAssist profile. |
| Claude API | Enter an Anthropic Console workspace API key and a model ID available to that workspace. The workspace is billed for API use. [Anthropic authentication](https://platform.claude.com/docs/en/api/overview) | Anthropic, through the Messages API. API billing is separate from a Claude.ai subscription. |
| Ollama | Start Ollama on this computer, download a model with a command such as `ollama pull llama3.2:3b`, and enter its name from `ollama list`. Use a server version that supports the `:local` source selector. [Ollama setup](https://docs.ollama.com/quickstart) | The local server at `127.0.0.1:11434`. Once the model is downloaded, you can work offline. |

In **AI chat**, select **General chat** and choose a model above the message box. With Codex set to Automatic in Settings, the chat looks for GPT-6.3 Astra, then GPT-6.2 Astra among the first 20 models. Scroll for more models. Loading more leaves your selection in place. Changing the chat model leaves your global settings in place.

Select **Profile and experience** to ask for a LinkedIn post or interview examples based on your work. Each message then includes your current profile, contacts, salary preferences, workplaces, projects, achievements and cases. Starting or reopening a chat clears the checkbox. Earlier replies can still contain personal details. Start a new chat to exclude them.

Open a general résumé draft or a draft for a vacancy. Choose **Improve with AI** in reading mode or **Suggest an edit with AI** in the editor. Both buttons send the editable text and a short instruction to your configured provider. For résumés with the standard Selected experience section, the model receives case descriptions. The header, Contact block, case titles and project captions stay local. Contact details typed into a case description or letter may appear in the request. If the AI changes a figure or drops important details from a case, the editor can keep the original case and show other edits. The message below the button identifies skipped cases and explains why. If there are no changes, the editor says so. Review the suggestion, select **Apply to draft** if you want to use it, and save a version. Collection backups omit provider credentials.

To ask about a role, open the **Chat** tab on the vacancy and choose a provider. You can preview the description before sending. Each request includes the title, company, skills, up to 12,000 characters of the job description, your question, and up to 32 recent messages within a 48,000-character history limit. The chat is stored locally per vacancy. **Clear history** removes it from the current database after confirmation.

## Backups

CareerAssist stores its SQLite database in your operating system’s user data directory. On Linux the path is `${XDG_DATA_HOME:-~/.local/share}/app.careerassist.desktop/careerassist.sqlite3`.

Use **Settings → General → Manage backups → Save a backup** to export a portable JSON file. Keep it with your private documents. It includes your profile, preferences, applications, history, document versions, vacancy chats and catalog links. Export call recordings separately with **Save WAV…**.

> **Restoring a backup replaces the entire local collection and deletes call recordings, rehearsal voice messages and recorded answers with their original transcripts.** Save a current backup and export your audio first. Select **Choose a backup to restore** and check the record counts before confirming. To add selected records to your collection, use [jobAssist JSON import](#import-experience).

## Command-line quickstart

Run these commands from the repository root with stable Rust and Cargo. Cargo downloads dependencies on the first build, and the compiled CLI works offline. Text and HTML reports from the CLI are in Russian. The demo uses a fictional Backend Engineer vacancy.

```sh
cargo run --locked -- demo
cargo run --locked -- demo report.html
```

Open `report.html` in a browser and select the case title next to a requirement to see the supporting details. Use the browser's print dialog to print or save a PDF. Choose a new filename each time. The CLI refuses to overwrite an existing file.

In the fictional Backend Engineer example, the candidate has evidence for two of three required skill groups. The Rust entry links to a case about moving event retries to a separate worker. Over one quarter, the share of manual recoveries fell from 8% to 2%. Kafka appears only in their profile.

### Generate a report from your own data

1. Create a `private/` directory. Copy [experience.json](../examples/experience.json) and [vacancy.json](../examples/vacancy.json) into `private/` and replace the examples with your data. You can also save the jobAssist response bodies for `GET /api/v2/experience` and `GET /api/v2/vacancies/{id}` from your browser's Network tab. The CLI accepts both plain objects and responses with a `data` wrapper.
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

The jobAssist v2 input models are in `src/model.rs`, the matching rules are in `src/brief.rs`, and the text and HTML renderers are in `src/render.rs`. You can reproduce the demo with `careerassist demo` after running `cargo install --path . --locked`. When contributing matching rules, add a fictional experience and requirement pair with the expected outcome. [Project instructions (in Russian)](../AGENTS.md) · [Project handoff (in Russian)](handoff.md)

```sh
cargo fmt --all --check
cargo test --workspace --locked
cargo clippy --workspace --locked --all-targets -- -D warnings
node --test tests/ui/*.test.mjs
```

GitHub Actions runs checks on pushes, on pull request creation and updates, and on manual dispatch. [CI jobs and local equivalents (in Russian)](blueprints/testing.md) · [Product research and roadmap (in Russian)](product.md)

Licensed under the [MIT License](../LICENSE).
