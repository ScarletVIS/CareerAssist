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

function heading(line) {
  const [label] = line.split(":", 1);
  if (headings.has(label.trim().toLowerCase())) {
    return line.includes(":") ? line.slice(0, label.length + 1) : line;
  }
  if (/^#{1,6}\s+\S/.test(line)) return line;
  return "";
}

function shortLine(line) {
  return line.length <= 80 && !/[.!?…]$/.test(line) && !/^[-•*]\s/.test(line);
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
function blocks(text, projects) {
  const result = [];
  let current;
  let blankLines = 0;
  for (const raw of text.replace(/\r\n?/g, "\n").split("\n")) {
    const line = raw.trim();
    if (!line) {
      blankLines++;
      current = null;
      continue;
    }
    const project = projects.has(line);
    const title = project ? line : heading(line);
    if (!current || title) {
      current = {title, project, blankLines, lines: []};
      blankLines = 0;
      result.push(current);
    }
    if (!title) current.lines.push(raw);
    else if (title !== line) current.lines.push(line.slice(title.length).trimStart());
  }
  return result;
}

export function readingSections(text, {kind = "text", lang = "ru", sources = []} = {}) {
  const projects = new Set((sources ?? []).map(source => source?.title?.trim()).filter(Boolean));
  const parts = blocks(text ?? "", projects);
  const sections = [];
  const resume = kind === "resume";
  const letter = kind === "letter";
  const english = lang === "en";
  let header = resume;
  let experience = false;
  for (const {title, project, blankLines, lines} of parts) {
    const previous = sections.at(-1);
    if (header && !title && lines.length === 1 && shortLine(lines[0]) &&
        (!previous || previous.body.split("\n").length < 4)) {
      if (previous) previous.body += "\n" + lines[0];
      else sections.push({title: english ? "Profile" : "Профиль", body: lines[0], level: 1, heading: false});
      continue;
    }
    header = false;
    if (title) {
      if (!project) experience = /^(примеры из опыта|selected experience):?$/i.test(title);
      sections.push({title, body: lines.join("\n"), level: project ? 2 : 1, heading: true});
    } else if (resume && experience && !projects.size && lines.length > 1 && shortLine(lines[0])) {
      // Older copies can have the generated experience block but no source IDs.
      sections.push({title: lines[0], body: lines.slice(1).join("\n"), level: 2, heading: true});
    } else if (previous?.heading && (!previous.body ||
        (!letter && !/^(навыки|skills|стек|stack):?$/i.test(previous.title)))) {
      previous.body += (previous.body ? "\n".repeat(blankLines + 1) : "") + lines.join("\n");
    } else {
      const number = sections.length + 1;
      const label = english ? "Paragraph" : "Абзац";
      sections.push({title: label + " " + number, body: lines.join("\n"), level: 1, heading: false});
    }
  }
  return sections;
}
