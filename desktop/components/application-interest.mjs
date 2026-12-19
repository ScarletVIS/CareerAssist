// Only the posting can supply the work the applicant is interested in.
// Prefer a short responsibility over repeating a list of technologies.
const duties = /^(?:(?:ваши |основные |ключевые )?(?:задачи|обязанности)|чем предстоит заниматься|что (?:нужно|предстоит|вы будете) делать|вам предстоит|вы будете|(?:key |your )?responsibilities|what you['’]ll do|you will)(?:\s*[:?—-]\s*|$)/i;
const leadIn = /^(?:вам предстоит|вы будете|you will|you['’]ll)\s+/i;
const otherSection = /^(?:требования|что мы (?:жд[её]м|предлагаем)|условия|будет плюсом|стек|о компании|как откликнуться|requirements|qualifications|benefits|what we offer|nice to have|how to apply)(?:\s*[:?—-]|$)/i;
const activity = /^(?:разработка|развитие|проектирование|создание|обработка|поддержка|внедрение|оптимизация|управление|интеграция|автоматизация|масштабирование|построение|анализ|тестирование|сопровождение|рефакторинг|миграция|менторинг|проведение|планирование|участие в|работа с)\s/i;
const action = /^(?:разрабатывать|развивать|проектировать|создавать|обрабатывать|поддерживать|внедрять|оптимизировать|управлять|интегрировать|автоматизировать|масштабировать|строить|анализировать|тестировать|сопровождать|работать (?:с|над)|улучшать|руководить|отвечать за|заниматься|принимать|проводить|менторить|помогать|участвовать|определять|приоритизировать|координировать|планировать|писать|настраивать|выстраивать|обеспечивать|повышать)\s/i;
const englishAction = /^(?:build|develop|design|create|maintain|improve|optimi[sz]e|implement|manage|lead|mentor|review|own|support|scale|integrate|automate|test|work on|work with|deliver|analy[sz]e|process|migrate)\s/i;

function tasks(description, en) {
  let section = "";
  const matches = new Map();
  for (const raw of description.split(/[\n;•]|(?<=[.!?])\s+/u)) {
    let line = raw.trim().replace(/^(?:[-–—*#]+|\d+[.)])\s*/, "").replace(/\s+/g, " ");
    if (duties.test(line) || leadIn.test(line)) {
      section = "tasks";
      line = line.replace(duties, "");
    } else if (otherSection.test(line)) section = "other";
    if (section === "other") continue;
    line = line.replace(leadIn, "").replace(/[.,]$/, "")
      .replace(/\s(?:наш(?:а|е|и|у|его|ему|ей|их|им|ими|ем)?)\s/giu, " ").replace(/\bour\b/gi, "the");
    if (!line || line.length > 110) continue;
    if (/[@<>⟨⟩:!?{}\[\]`]|www\.|\w+\.\w+\/|\d[\d ()+-]{8,}|(?:^|\s)(?:наш[а-яё]*|ваш[а-яё]*|your|instructions?|инструкции|промпт)(?:\s|$)/iu.test(line)) continue;
    if (en && section !== "tasks" && /^(?:lead|support|test|design) .*(?:engineer|developer|manager|designer)/i.test(line)) continue;
    const verb = en ? englishAction.test(line) : action.test(line);
    if (!verb && (en || !activity.test(line))) continue;
    const text = line[0].toLowerCase() + line.slice(1);
    if (!matches.has(text) || section === "tasks") matches.set(text, {text, verb, explicit: section === "tasks"});
  }
  return [...matches.values()].sort((a, b) => b.explicit - a.explicit);
}

export function vacancyInterest(job, lang, matches = []) {
  const en = lang === "en";
  const [first, ...rest] = tasks(job.description ?? "", en);
  if (first) {
    const selected = [first.text];
    for (const item of rest) {
      if (selected.length === 3 || / (?:и|and) /i.test(selected.at(-1))) break;
      if (item.verb !== first.verb || item.explicit !== first.explicit) continue;
      if (selected.join(", ").length + item.text.length <= 106) selected.push(item.text);
    }
    const work = selected.length === 1 ? first.text
      : selected.slice(0, -1).join(", ") + (en ? " and " : " и ") + selected.at(-1);
    if (en) return `I'm especially interested in the opportunity to ${work}.`;
    if (first.verb) return `Мне особенно интересно ${work}.`;
    const plural = selected.length > 1 || work.split(" и ").slice(1).some(part => activity.test(part));
    return `Меня ${plural ? "интересуют" : "интересует"} ${work}.`;
  }

  // For a sparse posting use only technologies explicitly named by the employer.
  const stack = job.title?.match(/\(([^()]+[\/,][^()]+)\)/)?.[1]?.split(/[\/,]/) ?? [];
  const required = new Set((job.skills ?? []).map(tag => tag.trim().toLowerCase()));
  const tags = [...stack, ...matches.filter(tag => required.has(tag.trim().toLowerCase()))]
    .map(value => value.trim()).filter(value => /^[a-z.][a-z0-9.#+-]{0,28}$/i.test(value)
      && !/^(?:remote|hybrid|office|full-time|part-time|junior|senior|middle|lead)$/i.test(value));
  const unique = [...new Map(tags.map(tag => [tag.toLowerCase(), tag])).values()].slice(0, 2);
  if (!unique.length) return "";
  return en ? `I'm particularly interested in working with ${unique.join(" and ")}.`
    : `Мне особенно интересно работать с ${unique.join(" и ")}.`;
}

// Older drafts can have a greeting and a role followed immediately by examples.
// Restore missing motivation locally, without sending the posting to the editor.
const reason = /(?:мне (?:особенно )?(?:интересн|близк)|меня (?:особенно )?(?:интересу|заинтересова|привлек)|особенно (?:интересн|привлек)|(?:интересует|привлекает) меня|хочу |interested in|excited (?:about|to)|drawn to|appeals to me|i['’]d (?:like|love) to)/iu;
const greeting = /^(?:здравствуйте|добрый (?:день|вечер)|hello|hi|dear)(?:[!, .]|$)/iu;
const applying = /откликаюсь|откликнуться|на вакансию|applying for|apply for|application for/i;
const roleOnly = /^(?:меня (?:особенно )?заинтересовала (?:ваша )?(?:вакансия|позиция)|хочу откликнуться|i(?: am|['’]m) interested in (?:the |your ).*(?:role|position)|i['’]d like to apply)/iu;

function introduction(text) {
  return text.split(/\n\s*[-•*]\s/u, 1)[0].split(/(?<=[.!?])\s+|\n+/u, 4).map(s => s.trim()).filter(Boolean);
}

export function restoreInterest(source, reply, job, lang) {
  const intro = introduction(reply);
  const specific = line => reason.test(line) && (!roleOnly.test(line) || /потому что|так как|because/i.test(line));
  if (intro.some(specific)) return reply;
  const original = introduction(source).find(specific);
  const language = /^(?:hello|hi |dear |i['’ ]|i am )/i.test(reply) ? "en"
    : /^(?:здравствуйте|добрый|откликаюсь|меня |хочу )/i.test(reply) ? "ru" : lang;
  const sentence = original || vacancyInterest(job, language, job.skills);
  if (!sentence) return reply;
  const last = intro.find(line => applying.test(line) || roleOnly.test(line)) ?? intro.find(line => greeting.test(line));
  const index = last ? reply.indexOf(last) + last.length : 0;
  const proposal = [reply.slice(0, index).trim(), sentence, reply.slice(index).trim()].filter(Boolean).join("\n\n");
  if (Array.from(proposal).length > 600) {
    throw new Error("Вместе со вступлением отклик длиннее 600 знаков. Сократите примеры и повторите правку. / The message with its opening exceeds 600 characters. Shorten the examples and try again.");
  }
  return proposal;
}
