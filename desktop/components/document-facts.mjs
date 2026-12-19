// Only material already selected in the editor is eligible for a document.
// Keep the original story intact, including notes useful during an interview.
const pending = /^(?:статус|проверки|тесты|status|tests|in progress|открыто|осталось|что осталось|дальше|планы|следующие шаги|к выполнению|нужно сделать|в работе|todo|to do|open(?: items)?|pending|next steps|follow[- ]?ups?)(?:\s*[:.\-–—]|$)/iu;
const ticket = /\b(?!(?:utf|sha|iso|rfc|http)-)[A-Z][A-Z0-9_]{1,15}-\d+\b|tracker\.yandex|youtrack\.|\/browse\/|\/issues\//iu;
const unverified = /не подтвержд|не проверен|unverified|unconfirmed|not (?:yet )?(?:verified|confirmed)/iu;
const unfinished = /(?:^|\s)(?:todo|fixme|wip)\b|(?:^|\s)(?:(?:нужно|надо)(?!\s+было)|предстоит|планирую|планируется|не успел[аи]?|пока не|ещ[её] не)\s|\b(?:not yet|needs? to|still pending)\b/iu;
const log = /на деве|локально\s*[:.,]|убил[аи]? процессы|lock_wait_timeout|\d+ зел[её]ных|\bon dev\b/iu;

function internal(line) {
  return ticket.test(line) || unverified.test(line) || unfinished.test(line) || log.test(line);
}

function unmark(line) {
  return line.trim().replace(/^(?:[-•*#]+|\d+[.)])\s+/, "").replaceAll("**", "").trim();
}

export function hasWorkNotes(value) {
  return value.split(/\r?\n/).map(unmark).some(line => pending.test(line) || internal(line));
}

// Use complete sentences and stop at log sections. The brief letter and the
// full résumé share this boundary, but only the letter needs one sentence.
function* sentences(value, lang) {
  if (!value) return;
  // A caveat can invalidate a measured outcome even in a later paragraph.
  // A separate follow-up section does not undo a documented implementation.
  const uncertain = unverified.test(value);
  const lines = value.split(/\r?\n/).map(unmark);
  const end = lines.findIndex(line => pending.test(line));
  if (uncertain && (end < 0 || lines.slice(0, end).some(line => unverified.test(line)))) return;
  const segmenter = new Intl.Segmenter(lang, {granularity: "sentence"});
  for (const line of lines) {
    if (pending.test(line)) break;
    if (!line || internal(line)) continue;
    let text = "";
    for (const {segment, index} of segmenter.segment(line)) {
      text += segment;
      // ICU can split just before the N in .NET.
      if (index + segment.length < line.length && !/\s$/u.test(segment)) continue;
      const sentence = text.trim();
      text = "";
      if (pending.test(sentence)) return;
      if (uncertain && (/\d/u.test(sentence) || !completed.test(sentence))) continue;
      if (sentence && !/[:,;]$/.test(sentence)) yield sentence;
    }
  }
}

export function fact(value, lang) {
  for (const sentence of sentences(value, lang)) {
    return sentence.length <= 360 ? sentence : "";
  }
  return "";
}

const completed = /^(?:я )?(?:исправил|перен[её]с|настроил|добавил|реализовал|подключил|внедрил|разработал|оптимизировал|устранил|обновил|написал|изменил|выделил|разделил|перев[её]л|создал|(?:i )?(?:implemented|configured|added|fixed|deployed|built|migrated|updated)\b)/iu;
const observation = /мониторинг|дашборд|алерт|трассировк|метрик|grafana|sentry|prometheus|monitoring|dashboard|alerting|telemetry/iu;
const performance = /нагрузк|потреблени|ресурс|ошиб[ок]|задержк|время ответа|\b(?:cpu|ram|latency|errors?|load|resource usage|memory usage|response time)\b/iu;
const improvement = /сниз|сократ|уменьш|упал|упали|снижени|сокращени|падени|вырос|с \d.+ до |\b(?:fell|dropped|decreased|reduced|cut|from .+ to)\b/iu;
const intervention = /к[еэ]шировал|оптимизир|устранил|исправил|ограничил|переработал|переписал|заменил|вынес|(?:настроил|внедрил|добавил|включил)[аи]? (?:к[еэ]ш|индекс)|за сч[её]т|\b(?:optimi[sz]ed|fixed|limited|replaced|rewrote|cached|moved|added (?:an? )?(?:index|cache)|by (?:adding|fixing|caching|optimizing))\b/iu;

function performanceGain(text) {
  return performance.test(text) && improvement.test(text) && /\d/u.test(text);
}

// Installing an observability tool alone does not explain a performance gain.
function missingCause(action, result) {
  return observation.test(action + " " + result) && (performanceGain(action) || performanceGain(result)) &&
    !intervention.test(action + " " + result);
}

export function documentCase(story, lang) {
  let action = fact(story.action, lang);
  let result = fact(story.result, lang);
  if (missingCause(action, result)) {
    const change = [...sentences(story.action, lang)].find(item => intervention.test(item) && item.length <= 360);
    if (change) action = change;
    else {
      if (performanceGain(action)) action = "";
      if (performanceGain(result)) result = "";
    }
  }
  const title = story.title ?? "";
  if (hasWorkNotes(title) || (!action && !result && hasWorkNotes([story.action, story.result].join("\n")))) return null;
  return {...story, action, result: result === action ? "" : result};
}

function passage(value, lang, limit, seen, priority) {
  const parts = [];
  for (const sentence of sentences(value, lang)) {
    const key = sentence.toLowerCase().replace(/[.!?…]+$/, "");
    if (seen.has(key) || sentence.length > 600) continue;
    if (parts.length === limit) {
      // The actual fix or measurement can appear after setup details.
      if (!priority || parts.some(priority)) break;
      if (!priority(sentence)) continue;
      parts.pop();
    }
    seen.add(key);
    parts.push(sentence);
  }
  return parts;
}

function paragraph(parts) {
  return parts.map((part, i) => i < parts.length - 1 && !/[.!?…]$/.test(part) ? part + "." : part).join(" ");
}

export function resumeCase(story, lang) {
  if (hasWorkNotes(story.title ?? "")) return null;
  const seen = new Set();
  const problem = paragraph(passage(story.problem, lang, 2, seen));
  let steps = passage(story.action, lang, 4, seen, item => intervention.test(item));
  let outcomes = passage(story.result, lang, 2, seen, performanceGain);
  let hint;
  if (missingCause(paragraph(steps), paragraph(outcomes))) {
    steps = steps.filter(step => !performanceGain(step));
    outcomes = outcomes.filter(outcome => !performanceGain(outcome));
    hint = "cause";
  }
  const action = paragraph(steps);
  const result = paragraph(outcomes);
  if (!action && !result) return null;
  if (!hint && !problem && !result && steps.length === 1 && action.length < 90) hint = "outcome";
  const assessment = /^(?:оценил|изучил|наш[её]л причину|проанализировал|estimated|assessed|analy[sz]ed|identified)/iu;
  const purpose = /предназначен|планировал|intended for|designed for/iu;
  const vagueFix = /^(?:исправил[аи]? (?:оба |все )?(?:баг[аи]?|ошибк[уи])|fixed (?:both |the )?(?:bugs?|issues?))[.!]?$/iu;
  if (!hint && (!action || (steps.length === 1 && assessment.test(action) &&
      (purpose.test(result) || vagueFix.test(result))))) hint = "action";
  return {...story, problem, action, result, hint};
}

function captionKey(value) {
  return value.trim().replace(/\s+/gu, " ").toLowerCase()
    .replace(/^(?:«(.+)»|“(.+)”|"(.+)")$/u, "$1$2$3");
}

// Project captions are part of the saved résumé, so a later rename cannot
// change the text of a version the applicant has already sent.
export function projectCaption(story, lang) {
  const name = story.projectName?.trim().replace(/\s+/gu, " ");
  if (!name) return "";
  const title = captionKey(story.title ?? "");
  const key = captionKey(name);
  if (key === title || key === captionKey(title.replace(/^(?:проект|project)\s+/u, ""))) return "";
  const quoted = /^(?:«.+»|“.+”|".+")$/u.test(name);
  if (lang === "en") return quoted ? `Project ${name}` : `Project “${name}”`;
  return quoted ? `Проект ${name}` : `Проект «${name}»`;
}

export function isProjectCaption(line) {
  return /^(?:Проект|Project)\s+(?:«.+»|“.+”|".+")$/iu.test(line);
}

export function contactBlock(profile, lang) {
  const en = lang === "en";
  const names = {email: "Email", github: "GitHub", linkedin: "LinkedIn", telegram: "Telegram",
    phone: en ? "Phone" : "Телефон", website: en ? "Website" : "Сайт", other: en ? "Other" : "Другое"};
  const contacts = [...(profile.details?.contacts ?? [])].sort((a, b) => Number(!!b.primary) - Number(!!a.primary));
  const lines = new Set();
  for (const {kind, value} of contacts) {
    const text = value?.trim();
    if (text) lines.add((names[kind] ?? names.other) + ": " + text);
  }
  return lines.size ? [en ? "Contact" : "Контакты", ...lines].join("\n") : "";
}
