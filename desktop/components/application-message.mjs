import {vacancyInterest} from "./application-interest.mjs";
import {fact} from "./document-facts.mjs";

const limit = 600;

export function mentionsSkill(text, skill) {
  const literal = skill.replace(/[.*+?^$(){}|[\]\\]/g, "\\$&");
  return new RegExp("(?:^|[^\\p{L}\\p{N}_+#])" + literal + "(?![\\p{L}\\p{N}_+#])", "iu").test(text);
}

function shortField(value, maximum) {
  const text = (value ?? "").trim().replace(/\s+/g, " ");
  return text.length <= maximum ? text : "";
}

function sentence(value, lang) {
  const text = fact(value, lang);
  return text && !/[.!?…]$/.test(text) ? text + "." : text;
}

function examples(story, lang, single) {
  const action = sentence(story.action, lang);
  const result = sentence(story.result, lang);
  const title = shortField(story.title, 100);
  const options = [];
  if (action && result && action !== result) options.push({text: action + " " + result, outcome: true, pair: true});
  if (result) options.push({text: result, outcome: true});
  if (action && action !== result) options.push({text: action});
  if (title) {
    const text = lang === "en" ? `One example of my work is “${title}”.` : `Один из примеров моей работы — «${title}».`;
    options.push({text: single ? text : title, titleOnly: true});
  }
  return options.filter(option => option.text.length <= limit);
}

// At most four alternatives per case and three cases. Reserve a complete
// example for every source before spending space on additional detail.
function evidence(stories, lang, fits) {
  const single = stories.length === 1;
  let drafts = [{lines: [], titles: 0, outcomes: 0, pairs: 0}];
  for (const story of stories) {
    const options = examples(story, lang, single);
    drafts = drafts.flatMap(draft => options.map(option => ({
      lines: [...draft.lines, option.text],
      titles: draft.titles + Number(!!option.titleOnly),
      outcomes: draft.outcomes + Number(!!option.outcome),
      pairs: draft.pairs + Number(!!option.pair),
    })));
  }
  drafts.sort((a, b) => a.titles - b.titles || b.outcomes - a.outcomes || b.pairs - a.pairs);
  return drafts.find(fits);
}

export function applicationMessage(job, name, stories, skills, lang) {
  if (!stories.length || stories.length > 3) return "";
  const en = lang === "en";
  const title = shortField(job.title, 100);
  const company = shortField(job.company, 55);
  const greeting = en ? "Hello," : "Здравствуйте!";
  const interest = vacancyInterest(job, lang, skills);
  let opening;
  if (en) {
    const role = title ? `the ${title} position` : "the open position";
    opening = `${interest ? "I'm applying for" : "I'm interested in"} ${role}${company ? ` at ${company}` : ""}.`;
  } else {
    const role = interest ? "Откликаюсь на вакансию" : "Меня заинтересовала вакансия";
    opening = `${role}${title ? ` ${title}` : ""}${company ? ` в ${company}` : ""}.`;
  }
  const closing = en ? "I'd be happy to discuss how I could contribute to your team."
    : "С удовольствием обсужу задачи вашей команды.";
  const signature = shortField(name, 60);
  const message = proof => [greeting, opening, interest, proof, closing, signature].filter(Boolean).join("\n\n");

  const render = ({lines, outcomes}) => {
    if (lines.length === 1) return message(lines[0]);
    const heading = outcomes === lines.length
      ? (en ? "Selected achievements" : "Мои достижения")
      : (en ? "Examples of my work" : "Из моего опыта");
    return message(heading + "\n• " + lines.join("\n• "));
  };
  const draft = evidence(stories, lang, option => render(option).length <= limit);
  if (!draft) return "";
  if (stories.length > 1) return render(draft);

  let [proof] = draft.lines;
  const matches = skills.map(skill => shortField(skill, 35)).filter(Boolean).slice(0, 2);
  if (matches.length && !matches.some(skill => mentionsSkill(proof, skill))) {
    const experience = en ? `I have experience with ${matches.join(" and ")}.`
      : `У меня есть опыт работы с ${matches.join(" и ")}.`;
    const combined = [experience, proof].filter(Boolean).join(" ");
    if (message(combined).length <= limit) proof = combined;
  }
  return message(proof);
}
