use super::{
    Clarification, GenerationSource, Preparation, Question, Result, STALE, checked_current, commit,
    generation_source, question_key, valid_text, validate_questions,
};
use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const STALE_SOURCE: &str = "Вакансия изменилась во время проверки ответа. Откройте её заново. / The vacancy changed during the answer review. Reopen it.";
const EMPTY_ANSWER: &str =
    "Введите ответ для проверки. / Enter your answer before requesting a review.";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Review {
    mistakes: Vec<Mistake>,
    omissions: Vec<String>,
    follow_ups: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Mistake {
    quote: String,
    explanation: String,
}

const MAX_TURNS: usize = 32;
const INVALID_TURN: &str = "Проверьте выбранный вопрос и введите ответ до 2 000 символов. / Check the selected follow-up and enter up to 2,000 characters.";
const TURN_LIMIT: &str = "Для этого вопроса уже сохранено 32 ответа на уточнения. / This question already has 32 follow-up answers.";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Turn {
    pub parent: Option<usize>,
    pub question: String,
    pub answer: String,
    pub review: Review,
}

impl Question {
    fn same_question(&self, saved: &Self) -> bool {
        self.kind == saved.kind
            && self.question == saved.question
            && self.case_ids == saved.case_ids
            && self.topic == saved.topic
            && self.reference_answer == saved.reference_answer
    }

    pub(super) fn retain_feedback(&mut self, saved: Option<&mut Self>) {
        self.review = None;
        self.turns.clear();
        if let Some(saved) = saved
            && self.same_question(saved)
            && self.answer == saved.answer
            && self.clarifications == saved.clarifications
            && self.follow_up == saved.follow_up
        {
            self.review = saved.review.take();
            self.turns = std::mem::take(&mut saved.turns);
        }
    }

    // A recording may precede submission of the last prompt. All ancestors
    // must be existing answers from this exact branch, in order.
    pub(super) fn has_prompt_path(&self, path: &[String]) -> bool {
        let Some((last, ancestors)) = path.split_last() else {
            return true;
        };
        let mut parent = None;
        for prompt in ancestors {
            let Some(index) = self
                .turns
                .iter()
                .position(|t| t.parent == parent && t.question == *prompt)
            else {
                return false;
            };
            parent = Some(index);
        }
        self.parent_review(parent)
            .is_some_and(|review| review.follow_ups.contains(last))
    }

    fn parent_review(&self, parent: Option<usize>) -> Option<&Review> {
        match parent {
            None => self.review.as_ref(),
            Some(i) => self.turns.get(i).map(|turn| &turn.review),
        }
    }
}

impl Review {
    pub(crate) fn valid_for(&self, question: &str, answer: &str) -> bool {
        self.valid(answer, HashSet::from([question_key(question)]), 0)
    }

    fn valid(&self, answer: &str, mut seen: HashSet<String>, answered: usize) -> bool {
        !answer.trim().is_empty()
            && self.mistakes.len() <= 5
            && self.mistakes.iter().all(|entry| {
                valid_text(&entry.quote, 400)
                    && answer.contains(&entry.quote)
                    && valid_text(&entry.explanation, 800)
            })
            && self.omissions.len() <= 5
            && self.omissions.iter().all(|text| valid_text(text, 600))
            && (1..=4 + answered).contains(&self.follow_ups.len())
            && self.follow_ups.iter().all(|text| {
                if !valid_text(text, 400) {
                    return false;
                }
                let key = question_key(text);
                !key.is_empty() && seen.insert(key)
            })
    }
}

pub(super) fn valid_history(item: &Question) -> bool {
    let Some(review) = &item.review else {
        return item.turns.is_empty();
    };
    if item.turns.len() > MAX_TURNS {
        return false;
    }
    let root = HashSet::from([question_key(&item.question)]);
    let answered = item.turns.iter().filter(|t| t.parent.is_none()).count();
    if !review.valid(&item.answer, root.clone(), answered) {
        return false;
    }
    let mut seen = HashSet::new();
    let mut paths: Vec<HashSet<String>> = Vec::new();
    for (i, turn) in item.turns.iter().enumerate() {
        if turn.parent.is_some_and(|p| p >= i)
            || !valid_text(&turn.answer, 2000)
            || !seen.insert((turn.parent, &turn.question))
            || !item
                .parent_review(turn.parent)
                .is_some_and(|r| r.follow_ups.contains(&turn.question))
        {
            return false;
        }
        let mut path = turn.parent.map_or(&root, |p| &paths[p]).clone();
        path.insert(question_key(&turn.question));
        if !turn.review.valid(&turn.answer, path.clone(), 0) {
            return false;
        }
        paths.push(path);
    }
    true
}

pub(crate) fn checked_questions(
    conn: &Connection,
    id: i64,
    revision: &str,
    index: usize,
    item: &Question,
) -> Result<Vec<Question>> {
    validate_questions(std::slice::from_ref(item))?;
    if item.answer.trim().is_empty() {
        return Err(EMPTY_ANSWER.into());
    }
    let questions = checked_current(conn, id, Some(revision))?;
    let saved = questions.get(index).ok_or(STALE)?;
    if !item.same_question(saved) {
        return Err(STALE.into());
    }
    Ok(questions)
}

pub(crate) fn finish(
    conn: &mut Connection,
    source: &GenerationSource,
    revision: &str,
    index: usize,
    mut item: Question,
    mut review: Review,
) -> Result<Preparation> {
    let id = source.identity.vacancy_id;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if generation_source(&tx, id)? != *source {
        return Err(STALE_SOURCE.into());
    }
    let mut questions = checked_questions(&tx, id, revision, index, &item)?;
    item.retain_feedback(questions.get_mut(index));
    // Preserve the exact prompts for branches that were already answered.
    for turn in item.turns.iter().filter(|t| t.parent.is_none()) {
        let key = question_key(&turn.question);
        if let Some(prompt) = review
            .follow_ups
            .iter_mut()
            .find(|text| question_key(text) == key)
        {
            prompt.clone_from(&turn.question);
        } else {
            review.follow_ups.push(turn.question.clone());
        }
    }
    item.review = Some(review);
    questions[index] = item;
    commit(tx, id, questions)
}

pub(crate) struct FollowUp {
    pub index: usize,
    pub parent: Option<usize>,
    pub follow_up_index: usize,
    pub answer: String,
}

impl FollowUp {
    fn target<'a>(&self, item: &'a Question) -> Result<&'a str> {
        if item.turns.len() >= MAX_TURNS {
            return Err(TURN_LIMIT.into());
        }
        let question = item
            .parent_review(self.parent)
            .and_then(|r| r.follow_ups.get(self.follow_up_index))
            .ok_or(INVALID_TURN)?;
        if !valid_text(&self.answer, 2000)
            || item
                .turns
                .iter()
                .any(|t| t.parent == self.parent && t.question == *question)
        {
            return Err(INVALID_TURN.into());
        }
        Ok(question)
    }

    pub(crate) fn context(
        &self,
        conn: &Connection,
        id: i64,
        revision: &str,
    ) -> Result<(Question, String, Vec<Clarification>)> {
        let mut questions = checked_current(conn, id, Some(revision))?;
        if self.index >= questions.len() {
            return Err(STALE.into());
        }
        let item = questions.swap_remove(self.index);
        validate_questions(std::slice::from_ref(&item))?;
        let question = self.target(&item)?.to_owned();
        let mut history = Vec::new();
        let mut parent = self.parent;
        while let Some(i) = parent {
            let turn = &item.turns[i];
            history.push(Clarification {
                question: turn.question.clone(),
                answer: turn.answer.clone(),
            });
            parent = turn.parent;
        }
        history.push(Clarification {
            question: item.question.clone(),
            answer: item.answer.clone(),
        });
        history.reverse();
        Ok((item, question, history))
    }

    pub(crate) fn finish(
        self,
        conn: &mut Connection,
        source: &GenerationSource,
        revision: &str,
        review: Review,
    ) -> Result<Preparation> {
        let id = source.identity.vacancy_id;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if generation_source(&tx, id)? != *source {
            return Err(STALE_SOURCE.into());
        }
        let mut questions = checked_current(&tx, id, Some(revision))?;
        let item = questions.get_mut(self.index).ok_or(STALE)?;
        let question = self.target(item)?.to_owned();
        item.turns.push(Turn {
            parent: self.parent,
            question,
            answer: self.answer,
            review,
        });
        commit(tx, id, questions)
    }
}
