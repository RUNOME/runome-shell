//! The search of the overview, which also shows what applications find.

mod cards;
mod link;

use std::{
    io,
    sync::mpsc::{Receiver, channel},
};

use futures::channel::mpsc::{UnboundedSender, unbounded};
use rmutter::Waker;
use runome_settings_daemon::client::search::SearchProvider;
use tracing::warn;

use link::{Order, Report};

pub use cards::ResultCards;
pub use link::{Answer, ResultIcon, SearchResult};

/// The question that applications work on and their answers so far.
pub struct Search {
    orders: UnboundedSender<Order>,
    reports: Receiver<Report>,
    /// Counts the questions, so that late answers to old ones are known.
    number: u64,
    words: Vec<String>,
    /// The applications to ask, in the order of their results.
    providers: Vec<SearchProvider>,
    answers: Vec<Answer>,
    is_waiting: bool,
}

fn words_of(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_owned).collect()
}

impl Search {
    pub fn start(waker: Waker) -> io::Result<Self> {
        let (orders, received) = unbounded();
        let (sender, reports) = channel();
        link::start(received, sender, waker)?;
        Ok(Self::with(orders, reports))
    }

    fn with(orders: UnboundedSender<Order>, reports: Receiver<Report>) -> Self {
        Self {
            orders,
            reports,
            number: 0,
            words: Vec::new(),
            providers: Vec::new(),
            answers: Vec::new(),
            is_waiting: false,
        }
    }

    fn send(&self, order: Order) {
        if self.orders.unbounded_send(order).is_err() {
            warn!("The search for results of applications has ended");
        }
    }

    /// Asks the applications when the words changed, and takes in their answers.
    pub fn follow(&mut self, query: &str, providers: impl FnOnce() -> Vec<SearchProvider>) {
        let words = words_of(query);
        if words != self.words {
            if self.words.is_empty() {
                self.providers = providers();
            }
            self.ask(words);
        }
        for report in self.reports.try_iter() {
            match report {
                Report::Answer(number, answer) if number == self.number => {
                    self.answers.retain(|old| old.provider != answer.provider);
                    self.answers.push(answer);
                }
                Report::Finished(number) if number == self.number => self.is_waiting = false,
                Report::Answer(..) | Report::Finished(_) => {}
            }
        }
        let place = |answer: &Answer| self.providers.iter().position(|provider| *provider == answer.provider);
        self.answers.sort_by_key(place);
    }

    fn ask(&mut self, words: Vec<String>) {
        self.number += 1;
        self.words = words;
        self.is_waiting = !self.words.is_empty() && !self.providers.is_empty();
        if self.words.is_empty() {
            self.answers.clear();
        }
        // An empty question stops the work on the one before.
        self.send(Order::Ask {
            number: self.number,
            words: self.words.clone(),
            providers: if self.is_waiting {
                self.providers.clone()
            } else {
                Vec::new()
            },
        });
    }

    /// Returns what was found, where results of the word before stay until new ones arrive.
    pub fn answers(&self) -> impl Iterator<Item = &Answer> {
        self.answers.iter().filter(|answer| !answer.results.is_empty())
    }

    pub fn answer(&self, number: usize) -> Option<&Answer> {
        self.answers().nth(number)
    }

    pub fn is_waiting(&self) -> bool {
        self.is_waiting
    }

    /// Lets an application show a result, or everything it found when no number is given.
    pub fn open(&self, answer: usize, result: Option<usize>, token: String) {
        let Some(answer) = self.answer(answer) else {
            return;
        };
        let result = result.and_then(|number| answer.results.get(number));
        self.send(Order::Open {
            provider: answer.provider.clone(),
            result: result.map(|result| result.id.clone()),
            words: self.words.clone(),
            token,
        });
    }
}

#[cfg(test)]
mod tests {
    use futures::channel::mpsc::UnboundedReceiver;
    use std::sync::mpsc::Sender;

    use super::*;

    fn search() -> (Search, UnboundedReceiver<Order>, Sender<Report>) {
        let (orders, received) = unbounded();
        let (sender, reports) = channel();
        (Search::with(orders, reports), received, sender)
    }

    fn provider(app: &str) -> SearchProvider {
        SearchProvider {
            app: app.to_owned(),
            ..SearchProvider::default()
        }
    }

    fn answer(app: &str, title: &str) -> Answer {
        let result = SearchResult {
            title: title.to_owned(),
            ..SearchResult::default()
        };
        Answer {
            provider: provider(app),
            results: vec![result],
            more: 0,
        }
    }

    fn titles(search: &Search) -> Vec<&str> {
        search
            .answers()
            .map(|answer| answer.results[0].title.as_str())
            .collect()
    }

    #[test]
    fn answers_stand_in_the_order_of_the_applications() {
        let (mut search, _orders, reports) = search();
        let providers = || vec![provider("files"), provider("clocks")];
        search.follow("to", providers);
        assert!(search.is_waiting());
        for answer in [answer("clocks", "Tokyo"), answer("files", "today.txt")] {
            reports
                .send(Report::Answer(1, answer))
                .expect("the search takes answers");
        }
        reports.send(Report::Finished(1)).expect("the search takes answers");
        search.follow("to", providers);
        assert_eq!(titles(&search), ["today.txt", "Tokyo"]);
        assert!(!search.is_waiting());
    }

    #[test]
    fn late_answers_to_an_old_question_are_dropped() {
        let (mut search, _orders, reports) = search();
        let providers = || vec![provider("files")];
        search.follow("a", providers);
        reports
            .send(Report::Answer(1, answer("files", "old")))
            .expect("the search takes answers");
        search.follow("a", providers);
        search.follow("ab", providers);
        assert_eq!(titles(&search), ["old"]);
        reports
            .send(Report::Answer(1, answer("files", "late")))
            .expect("the search takes answers");
        reports
            .send(Report::Answer(
                2,
                Answer {
                    results: Vec::new(),
                    ..answer("files", "")
                },
            ))
            .expect("the search takes answers");
        search.follow("ab", providers);
        assert!(titles(&search).is_empty());
    }

    #[test]
    fn nothing_is_shown_after_the_words_are_gone() {
        let (mut search, mut orders, reports) = search();
        search.follow("a", || vec![provider("files")]);
        reports
            .send(Report::Answer(1, answer("files", "old")))
            .expect("the search takes answers");
        search.follow("a", Vec::new);
        search.open(0, Some(0), String::new());
        search.follow("  ", Vec::new);
        assert!(titles(&search).is_empty() && !search.is_waiting());
        let mut sent = std::iter::from_fn(|| orders.try_recv().ok());
        assert!(matches!(sent.next(), Some(Order::Ask { number: 1, .. })));
        assert!(matches!(sent.next(), Some(Order::Open { result: Some(_), .. })));
        assert!(matches!(sent.next(), Some(Order::Ask { providers, .. }) if providers.is_empty()));
    }
}
