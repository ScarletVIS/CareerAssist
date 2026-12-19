import {hasWorkNotes, isProjectCaption} from "./document-facts.mjs";

const unsafe = "ИИ изменил факты или структуру документа. Проверьте исходный текст и повторите правку. / The AI changed facts or document structure. Check the original and try again.";
const attachment = /прикрепля|прилагаю|во вложении|резюме приложено|\battach(?:ed|ing)?\b/iu;
const metrics = text => text.match(/\d+(?:[.,]\d+)*%?/g) ?? [];

function checked(source, reply) {
  const numbers = new Set(metrics(source).map(value => value.replace(",", ".")));
  if (!reply.trim() || hasWorkNotes(reply) || metrics(reply).some(value => !numbers.has(value.replace(",", "."))) ||
      (attachment.test(reply) && !attachment.test(source))) throw new Error(unsafe);
  return reply;
}

const cause = /благодаря|за сч[её]т|что позволил|что привел|в результате|поэтому|\b(?:thanks to|as a result|thereby|which (?:led to|reduced|cut))\b/iu;
const sentences = line => line.split(/(?<=[.!?])\s+/u);
function words(text) {
  const tokens = text.toLowerCase().replaceAll("ё", "е").match(/[\p{L}\p{N}]{4,}/gu) ?? [];
  // A count written as a digit or in a different case can also change
  // the noun ending, e.g. «три бота» becomes «для трёх ботов».
  return tokens.map(token => token.replace(/^([а-я]{3,}?)(ами|ями|ого|ему|ому|ов|ев|ей|ам|ям|ах|ях|ом|ем|а|я|у|ю|ы|и|е)$/u, "$1"));
}
const normalize = text => text.trim().replace(/\s+/gu, " ");

const counts = new Map([
  ["один одна одно одного одной one", 1], ["два две двух двумя two", 2],
  ["три трех трем тремя three", 3], ["четыре четырех four", 4],
  ["пять пяти five", 5], ["шесть шести six", 6], ["семь семи seven", 7],
  ["восемь восьми eight", 8], ["девять девяти nine", 9], ["десять десяти ten", 10],
].flatMap(([forms, number]) => forms.split(" ").map(word => [word, String(number)])));

function measurements(text) {
  const value = text.toLowerCase().replaceAll("ё", "е")
    .replace(/\p{L}+/gu, word => counts.get(word) ?? word);
  const quantity = /(\d+(?:[.,]\d+)*)\s*(%|(?:мс|миллисекунд[аыу]?|ms|milliseconds?|с|сек|секунд[аыу]?|s|sec|seconds?|мин|минут[аыу]?|min|minutes?|[кмгт]б|[kmgt]b)(?!\p{L}))?/gu;
  return [...value.matchAll(quantity)].map(([, number, unit = ""]) => {
    if (/^(мс|миллисекунд|ms|millisecond)/.test(unit)) unit = "ms";
    else if (/^(с|s)/.test(unit)) unit = "s";
    else if (/^(мин|min)/.test(unit)) unit = "min";
    return number.replace(",", ".") + unit;
  }).join(" ");
}

// A paragraph break may move during editing. Check for a missing explanation
// by its content, including when a model joins two lines into one sentence.
function losesContext(original, revision) {
  const before = normalize(original);
  const after = normalize(revision);
  if (after.length < before.length / 2 || (cause.test(after) && !cause.test(before))) return true;
  const facts = original.split(/\r?\n/).filter(Boolean).flatMap(sentences);
  if (facts.length < 2) return false;
  const retained = new Set(words(after));
  return facts.some(sentence => {
    const terms = words(sentence);
    return terms.length > 0 && !terms.some(word => retained.has(word));
  });
}

function plainEdit(source, kind) {
  return {text: source, review(reply) {
    if (kind === "letter") {
      const bullets = text => text.split(/\r?\n/).filter(line => /^\s*(?:[-•*]|\d+[.)])\s+/.test(line));
      const before = bullets(source);
      const after = bullets(reply);
      if (before.length > 1) {
        if (before.length !== after.length) throw new Error(unsafe);
        before.forEach((line, i) => checked(line, after[i]));
      }
    }
    if (kind) checked(source, reply);
    return {text: reply, changed: normalize(source) !== normalize(reply), issues: []};
  }};
}

// Accept cosmetic Markdown around the markers, but never infer which of
// several cases a block belongs to from paragraph order alone.
function replyFields(reply, count) {
  const text = reply.trim().replace(/^\x60{3}(?:text|plaintext|markdown)?\s*\n([\s\S]*?)\n\x60{3}$/iu, "$1").trim();
  const marker = /^[ \t]*(?:#{1,6}[ \t]+)?(?:\*\*|__|\x60)?(?:\[\[[ \t]*(\d+)[ \t]*\]\]|\[(\d+)\])(?:\*\*|__|\x60)?[ \t]*(?::[ \t]*)?/gm;
  const matches = [...text.matchAll(marker)];
  if (!matches.length && count === 1 && !text.includes("[[")) return [text];
  const ids = matches.map(match => Number(match[1] ?? match[2]));
  if (!matches.length || ids.some((id, i) => id < 1 || id > count || id <= ids[i - 1])) return [];
  const values = [];
  for (const [i, match] of matches.entries()) {
    const id = ids[i];
    // A missing marker may have concatenated two cases into the preceding one.
    if ((ids[i + 1] ?? count + 1) !== id + 1) continue;
    const value = text.slice(match.index + match[0].length, matches[i + 1]?.index).trim();
    if (!value.includes("[[")) values[id - 1] = value;
  }
  return values;
}

// Latin technical names in Russian prose are often typed in lowercase.
// In English, sentence-initial verbs alone do not identify a technology.
const latinTokens = text => text.matchAll(/\b[A-Za-z][a-zA-Z0-9_+#]{2,}/g);
function identifiers(text) {
  const mixed = /\p{Script=Cyrillic}/u.test(text);
  return [...latinTokens(text)].filter(({0: word, index}) => mixed || /[A-Z0-9_+#]/.test(word.slice(1)) ||
    (/[A-Z]/.test(word[0]) && !/(?:^|[.!?\n])\s*$/.test(text.slice(0, index))))
    .map(([word]) => word.toLowerCase());
}

function issueFor(field, value, titles, known) {
  if (!value || value.split("\n").some(line => titles.has(line.trim()) || isProjectCaption(line.trim()))) return "structure";
  if (hasWorkNotes(value)) return "notes";
  if (attachment.test(value) && !attachment.test(field.original)) return "attachment";
  if (measurements(field.original) !== measurements(value)) return "number";
  const original = new Set([...latinTokens(field.title + " " + field.original)].map(([word]) => word.toLowerCase()));
  for (const [word] of latinTokens(value)) {
    const name = word.toLowerCase();
    if (known.has(name) && !original.has(name)) return "technology";
  }
  if (field.title && losesContext(field.original, value)) return "context";
  return "";
}

function resumeEdit(source, fields, titles) {
  const text = fields.map((field, i) => "[[" + (i + 1) + "]]\n" + field.original).join("\n\n");
  const known = new Set(fields.flatMap(field => identifiers(field.original)));
  return {text, review(reply) {
    const edits = replyFields(reply, fields.length);
    const issues = [];
    let cursor = 0;
    let revised = "";
    for (const [i, field] of fields.entries()) {
      const value = edits[i];
      if (value && normalize(value) === normalize(field.original)) continue;
      const reason = issueFor(field, value, titles, known);
      if (reason) {
        issues.push({title: field.title, reason});
        continue;
      }
      revised += source.slice(cursor, field.start) + value;
      cursor = field.end;
    }
    return {text: revised + source.slice(cursor), changed: cursor > 0, issues};
  }};
}

// Record exact spans so the local header, contacts, project titles, spacing
// and any rejected blocks remain byte-for-byte as the user wrote them.
function checkWorkNotes(text) {
  if (hasWorkNotes(text)) {
    throw new Error("Уберите рабочие заметки и незавершённые задачи из черновика перед правкой ИИ. / Remove work notes and pending tasks before requesting an AI edit.");
  }
}

export function documentEdit(source, kind, sources = []) {
  if (kind !== "resume") {
    if (kind) checkWorkNotes(source);
    return plainEdit(source, kind);
  }
  const titles = new Set(sources.map(item => item.title.trim()));
  const section = /^(?:примеры из опыта|selected experience):?$/iu;
  const lines = source.split(/(?<=\n)/);
  const generated = lines.some(line => section.test(line.trim()));
  const fields = [];
  let start = 0;
  let offset = 0;
  let contact = false;
  let experience = false;
  let title = "";
  let afterTitle = false;
  let cases = 0;

  function flush() {
    const block = source.slice(start, offset);
    const original = block.trim();
    if (original && !contact && (!generated || experience)) {
      const position = start + block.indexOf(original);
      fields.push({original, title, start: position, end: position + original.length});
    }
  }
  for (const line of lines) {
    const label = line.trim();
    // Keep the project name in the original span alongside the case title.
    if (afterTitle && isProjectCaption(label)) {
      afterTitle = false;
      offset += line.length;
      start = offset;
      continue;
    }
    checkWorkNotes(label);
    const contacts = /^(?:контакты|contact):?$/iu.test(label);
    const project = titles.has(label) && (!generated || experience);
    afterTitle = project;
    if ((contact && !label) || contacts || section.test(label) || project) {
      flush();
      start = offset + line.length;
      contact = contacts;
      title = "";
      if (section.test(label)) experience = true;
      else if (project) {
        title = label;
        cases++;
      }
    }
    offset += line.length;
  }
  flush();
  if ((experience || cases) && (!cases || cases !== sources.length)) {
    throw new Error("Проверьте заголовки кейсов в резюме. Каждый должен совпадать с названием в источниках. / Check that each case heading matches its source title.");
  }
  if (!start) return plainEdit(source, kind);
  if (!fields.length) throw new Error("Добавьте описание опыта для правки. / Add some experience to edit.");
  return resumeEdit(source, fields, titles);
}
