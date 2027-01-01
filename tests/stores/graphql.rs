//! Just enough GraphQL to be as strict as a real service: a query gets only the fields that it names, and a field that
//! the service does not have is an error.

use regex::Regex;
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, iter::Peekable, sync::LazyLock};

pub struct Query {
    pub is_mutation: bool,
    pub fields: Vec<Field>,
}

pub struct Field {
    /// The name in the answer: "p0" in "p0: product(id: $p0)".
    pub key: String,
    /// The name with its arguments: "product(id, storeId)". The answers of a service have the same names, so a query
    /// with a missing argument finds nothing.
    pub name: String,
    pub arguments: BTreeMap<String, Value>,
    pub fields: Vec<Field>,
}

static WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$?\w+|[{}():]").expect("the pattern is valid"));

/// Reads the body of a request. None for a query that a real service refuses.
pub fn parse(body: &Value) -> Option<Query> {
    let (head, fields) = body["query"].as_str()?.split_once('{')?;
    let value = |word: &str| match word.strip_prefix('$') {
        // The head has to declare every variable that the fields use: "query Cart($storeId: ID!)".
        Some(name) if head.contains(&format!("{word}:")) => body["variables"].get(name).cloned(),
        Some(_) => None,
        None => Some(json!(word)),
    };
    let mut words = WORD.find_iter(fields).map(|word| word.as_str()).peekable();
    Some(Query {
        is_mutation: head.trim_start().starts_with("mutation"),
        fields: read_fields(&mut words, &value)?,
    })
}

/// Reads up to the end of a block.
fn read_fields<'a>(
    words: &mut Peekable<impl Iterator<Item = &'a str>>,
    value: &impl Fn(&str) -> Option<Value>,
) -> Option<Vec<Field>> {
    let mut fields = Vec::new();
    loop {
        let key = words.next().filter(|word| *word != "{")?;
        if key == "}" {
            return Some(fields);
        }
        let has_alias = words.next_if_eq(&":").is_some();
        let name = if has_alias { words.next()? } else { key };
        let mut arguments = BTreeMap::new();
        if words.next_if_eq(&"(").is_some() {
            while words.next_if_eq(&")").is_none() {
                let argument = words.next()?;
                words.next_if_eq(&":")?;
                arguments.insert(argument.to_string(), value(words.next()?)?);
            }
        }
        let has_fields = words.next_if_eq(&"{").is_some();
        let names: Vec<&str> = arguments.keys().map(String::as_str).collect();
        fields.push(Field {
            key: key.to_string(),
            name: match names.is_empty() {
                true => name.to_string(),
                false => format!("{name}({})", names.join(", ")),
            },
            arguments,
            fields: if has_fields {
                read_fields(words, value)?
            } else {
                Vec::new()
            },
        });
    }
}

/// Answers every field with what VALUE gives for it.
pub fn answer(fields: &[Field], mut value: impl FnMut(&Field) -> Option<Value>) -> Option<Value> {
    let answers = fields
        .iter()
        .map(|field| Some((field.key.clone(), value(field)?)));
    answers.collect::<Option<Map<_, _>>>().map(Value::Object)
}

/// Keeps only the fields that the query names.
pub fn select(value: &Value, fields: &[Field]) -> Option<Value> {
    match value {
        Value::Null => Some(Value::Null),
        Value::Array(items) => items.iter().map(|item| select(item, fields)).collect(),
        // A query has to name the fields of an object, and a text has none.
        Value::Object(object) if !fields.is_empty() => answer(fields, |field| {
            select(object.get(&field.name)?, &field.fields)
        }),
        Value::Object(_) => None,
        _ => fields.is_empty().then(|| value.clone()),
    }
}
