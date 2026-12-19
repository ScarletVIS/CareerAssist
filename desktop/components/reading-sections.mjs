// Presentation only. The editor and clipboard keep the original string.
const headings = new Set([
  "о себе", "профиль", "навыки", "ключевые навыки", "опыт", "опыт работы", "примеры из опыта",
  "проекты", "образование", "языки", "контакты", "о компании", "о команде", "о проекте",
  "задачи", "ваши задачи", "обязанности", "чем предстоит заниматься", "требования",
  "что мы ожидаем", "что мы предлагаем", "мы предлагаем", "условия", "условия работы",
  "будет плюсом", "стек", "стек технологий", "как откликнуться", "этапы отбора",
  "about me", "profile", "summary", "skills", "key skills", "experience", "work experience",
  "selected experience", "projects", "education", "languages", "contact", "about us",
  "about the role", "about the team", "responsibilities", "requirements", "qualifications",
  "what you'll do", "what we offer", "benefits", "nice to have", "tech stack", "stack", "how to apply",
]);

const caseDetail = /^(?:стек(?: технологий)?|задачи|обязанности|о проекте|(?:tech )?stack|responsibilities)\s*:?$/iu;

function heading(line) {
  const [label] = line.split(":", 1);
  if (headings.has(label.trim().toLowerCase())) {
    return line.includes(":") ? line.slice(0, label.length + 1) : line;
  }
  return "";
}

function shortLine(line) {
  return line.length <= 80 && !/[.!?…]$/.test(line) && !/^[-•*]\s/.test(line);
}

// Compare a whole heading, never a substring of a project description.
// Keep programming language names such as C, C++ and C# distinct.
function projectKey(title) {
  return title.normalize("NFKC").toLowerCase().replace(/ё/g, "е")
    .replace(/[^\p{L}\p{N}+#]+/gu, " ").trim();
}

function unmarkTitle(line) {
  return line.replace(/^#{1,6}\s+/, "").replace(/^(\*\*|__)(.+)\1(:?)$/, "$2$3").trim();
}

// Older edits sometimes dropped the opening word of a title. Only infer a
// shortened heading for an otherwise missing case, never from a lone keyword.
function shortenedProject(line, missing) {
  const key = projectKey(line);
  if (key.split(" ").filter(word => word.length >= 3).length < 2) return false;
  const matches = [...missing].filter(title => title.slice(title.indexOf(" ") + 1) === key);
  return matches.length === 1 && missing.delete(matches[0]);
}

// Use the same headings as the reader. Generated navigation labels and source
// titles absent from the text must never appear in the exported résumé.
export function resumePdfBlocks(text, sources) {
  const parts = readingSections(text, {kind: "resume", sources});
  const result = [];
  for (const part of parts) {
    if (part.heading) result.push({style: part.level === 2 ? "project" : "section", text: part.title});
    const lines = part.body.split("\n").map(line => line.trim()).filter(Boolean);
    if (!result.length && lines.length && shortLine(lines[0])) {
      result.push({style: "title", text: lines.shift()});
      if (lines.length && shortLine(lines[0])) result.push({style: "subtitle", text: lines.shift()});
    }
    for (const line of lines) result.push({style: "body", text: line});
  }
  return result;
}

// Split on blank lines and on explicit headings even when copied without
// surrounding blank lines. Preserve line breaks within the resulting blocks.
function blocks(text, projects, resume) {
  const result = [];
  let current;
  let blankLines = 0;
  let experience = false;
  let inCase = false;
  for (const raw of text.replace(/\r\n?/g, "\n").split("\n")) {
    const line = raw.trim();
    if (!line) {
      blankLines++;
      current = null;
      continue;
    }
    const markdown = /^#{1,6}\s+\S/.test(line);
    const label = resume ? unmarkTitle(line) : line;
    const section = heading(label);
    const markedTitle = markdown || (label !== line && shortLine(label));
    const project = resume && !/^[-•*]\s/.test(line) && (
      projects.has(projectKey(label)) || (experience && markedTitle && !section)
    );
    // Inside a case these labels describe the work. Promoting them to résumé
    // sections would also turn the entire description into comma-separated tags.
    if (inCase && !project && !markdown && caseDetail.test(section) && (!blankLines || section.endsWith(":"))) {
      current ??= result.at(-1);
      for (let i = 0; i < blankLines; i++) current.lines.push("");
      blankLines = 0;
      current.lines.push(raw);
      continue;
    }
    const title = project ? label : section || (markdown ? label : "");
    if (title && !project) experience = /^(примеры из опыта|selected experience):?$/i.test(title);
    // A pasted copy can start its first case directly below the section label.
    if (resume && experience && !projects.size && !title && current?.title &&
        !current.project && !current.lines.length && shortLine(line)) current = null;
    if (title) inCase = project;
    else if (resume && experience && !current && shortLine(line)) inCase = true;
    if (!current || title) {
      current = {title, project, experience, blankLines, lines: []};
      blankLines = 0;
      result.push(current);
    }
    if (!title) current.lines.push(raw);
    else if (title !== label) current.lines.push(label.slice(title.length).trimStart());
  }
  return result;
}

export function readingSections(text, {kind = "text", lang = "ru", sources = []} = {}) {
  const sections = [];
  const resume = kind === "resume";
  const projects = new Set((sources ?? []).map(source => projectKey(source?.title ?? "")).filter(Boolean));
  const parts = blocks(text ?? "", projects, resume);
  const missing = new Set(projects);
  for (const part of parts) if (part.project) missing.delete(projectKey(part.title));
  const letter = kind === "letter";
  const english = lang === "en";
  let header = resume;
  for (const {title, project, experience, blankLines, lines} of parts) {
    const previous = sections.at(-1);
    if (header && !title && lines.length === 1 && shortLine(lines[0]) &&
        (!previous || previous.body.split("\n").length < 4)) {
      if (previous) previous.body += "\n" + lines[0];
      else sections.push({title: english ? "Profile" : "Профиль", body: lines[0], level: 1, heading: false});
      continue;
    }
    header = false;
    if (title) {
      sections.push({title, body: lines.join("\n"), level: project ? 2 : 1, heading: true});
    } else if (resume && experience && lines.length > 1 && shortLine(lines[0]) &&
        (!projects.size || shortenedProject(lines[0], missing))) {
      // Older copies can also have the generated experience block but no source IDs.
      sections.push({title: lines[0], body: lines.slice(1).join("\n"), level: 2, heading: true});
    } else if (previous?.heading && (!previous.body ||
        (!letter && !/^(навыки|skills|стек|stack|контакты|contact):?$/i.test(previous.title)))) {
      previous.body += (previous.body ? "\n".repeat(blankLines + 1) : "") + lines.join("\n");
    } else {
      const number = sections.length + 1;
      const label = english ? "Paragraph" : "Абзац";
      sections.push({title: label + " " + number, body: lines.join("\n"), level: 1, heading: false});
    }
  }
  return sections;
}
