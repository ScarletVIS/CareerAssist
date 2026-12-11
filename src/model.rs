use serde::{Deserialize, de::DeserializeOwned};

/// jobAssist v2 returns a data envelope. Hand-authored files can use the resource directly.
pub fn parse<T: DeserializeOwned>(bytes: &[u8]) -> serde_json::Result<T> {
    let mut root: serde_json::Value = serde_json::from_slice(bytes)?;
    let data = root
        .get_mut("data")
        .map(serde_json::Value::take)
        .unwrap_or(root);
    serde_json::from_value(data)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Experience {
    pub skills: Vec<UserSkill>,
    pub work_experiences: Vec<Source>,
    pub projects: Vec<Source>,
    pub cases: Vec<Source>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserSkill {
    pub skill: Skill,
    pub years_of_experience: Option<f64>,
}

#[derive(Deserialize)]
pub struct Skill {
    pub id: Option<u64>,
    pub name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: u64,
    #[serde(alias = "position", alias = "name")]
    pub title: String,
    pub description: Option<String>,
    pub action: Option<String>,
    pub solution: Option<String>,
    pub result: Option<String>,
    pub skill_ids: Vec<u64>,
}

#[derive(Deserialize)]
pub struct Vacancy {
    pub title: String,
    pub company: Option<String>,
    pub analysis: Option<Analysis>,
}

#[derive(Deserialize)]
pub struct Analysis {
    pub status: String,
    pub skills: Vec<Requirement>,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Requirement {
    pub skill_id: u64,
    pub name: Option<String>,
    pub required: bool,
    pub any_of: Option<u64>,
    pub years: Option<u32>,
}
