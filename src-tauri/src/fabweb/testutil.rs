//! A fake fab.com for tests: answers from a script, in order, and records what was asked.
use super::page::Requester;
use super::{FabError, FabResponse};
use futures::future::BoxFuture;
use std::collections::VecDeque;
use std::sync::Mutex;

/// Answers requests from a script, in order, and records what was asked.
pub struct Fake {
    answers: Mutex<VecDeque<Result<FabResponse, FabError>>>,
    calls: Mutex<Vec<String>>,
}
impl Fake {
    pub fn new(answers: Vec<Result<FabResponse, FabError>>) -> Fake {
        Fake {
            answers: Mutex::new(answers.into()),
            calls: Mutex::new(vec![]),
        }
    }
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}
impl Requester for Fake {
    fn request<'a>(
        &'a self,
        method: &'a str,
        path: &'a str,
        body: Option<String>,
    ) -> BoxFuture<'a, Result<FabResponse, FabError>> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("{method} {path} {}", body.unwrap_or_default()));
        let a = self
            .answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Err(FabError::Other("no more answers".into())));
        Box::pin(async move { a })
    }
}

pub fn ok(status: u16, body: &str) -> Result<FabResponse, FabError> {
    Ok(FabResponse {
        status,
        body: body.into(),
    })
}
