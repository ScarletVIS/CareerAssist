const limit = 600;

export function mentionsSkill(text, skill) {
  const literal = skill.replace(/[.*+?^$(){}|[\]\\]/g, "\\$&");
  return new RegExp("(?:^|[^\\p{L}\\p{N}_+#])" + literal + "(?![\\p{L}\\p{N}_+#])", "iu").test(text);
}

function shortField(value, maximum) {
  const text = (value ?? "").trim().replace(/\s+/g, " ");
  return text.length <= maximum ? text : "";
}

// Take a whole sentence or list item. An overlong fact is safer to omit
// than to cut off a qualification, unit or part of a number.
function firstFact(value, lang) {
  const line = (value ?? "").trim().split(/[\r\n]/, 1)[0].replace(/^(?:[-•*]|\d+[.)])\s+/, "");
  if (!line) return "";
  const sentences = new Intl.Segmenter(lang, {granularity: "sentence"}).segment(line);
  let text = "";
  for (const {segment} of sentences) {
    text += segment;
    // ICU can split just before the N in .NET. Require a word boundary.
    if (/\s$/u.test(segment)) break;
  }
  text = text.trim();
  if (!text || /[:,;]$/.test(text)) return "";
  return /[.!?…]$/.test(text) ? text : text + ".";
}

export function applicationMessage(job, name, story, skills, lang) {
  const en = lang === "en";
  const title = shortField(job.title, 100);
  const company = shortField(job.company, 55);
  const greeting = en ? "Hello," : "Здравствуйте!";
  const opening = en
    ? `I'm applying for ${title ? `the ${title} position` : "the open position"}${company ? ` at ${company}` : ""}.`
    : `Откликаюсь на ${title ? `вакансию «${title}»` : "вашу вакансию"}${company ? ` в компании «${company}»` : ""}.`;
  const closing = en ? "I'd be happy to discuss how I could contribute to your team."
    : "С удовольствием обсужу задачи вашей команды.";
  const signature = shortField(name, 60);
  const message = proof => [greeting, opening, proof, closing, signature].filter(Boolean).join("\n\n");

  const result = firstFact(story?.result, lang);
  const action = firstFact(story?.action, lang);
  let proof = result.length <= 240 ? result : "";
  if (action !== proof && action.length <= 200) {
    const both = [action, proof].filter(Boolean).join(" ");
    if (message(both).length <= limit) proof = both;
  }
  const project = shortField(story?.title, 100);
  if (!proof && project) proof = en ? `One example of my work is “${project}”.`
    : `Один из примеров моей работы — «${project}».`;

  const matches = skills.map(skill => shortField(skill, 35)).filter(Boolean).slice(0, 2);
  if (matches.length && !matches.some(skill => mentionsSkill(proof, skill))) {
    const experience = en ? `I have experience with ${matches.join(" and ")}.`
      : `У меня есть опыт работы с ${matches.join(" и ")}.`;
    const combined = [experience, proof].filter(Boolean).join(" ");
    if (message(combined).length <= limit) proof = combined;
  }
  return message(proof);
}
