//! Asks applications over the bus what fits to the words of a search.

use std::{
    collections::HashMap,
    io,
    pin::pin,
    sync::{Arc, mpsc::Sender},
    thread,
    time::Duration,
};

use async_io::Timer;
use futures::{
    StreamExt,
    channel::mpsc::UnboundedReceiver,
    future::{Either, select},
    stream::FuturesUnordered,
};
use rmutter::Waker;
use rtk::Pixmap;
use runome_settings_daemon::client::search::SearchProvider;
use tracing::{debug, warn};
use zbus::{Connection, OwnedVariant, Variant, connection::Builder};

use crate::image_data::ImageData;

/// Applications are asked when no letter followed for so long.
const TYPING_PAUSE: Duration = Duration::from_millis(150);
/// An application that has to start first may take so long.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
/// More results of one application are only counted.
pub const MAX_ROWS: usize = 5;

/// Something an application found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchResult {
    pub id: String,
    pub title: String,
    pub text: String,
    pub icon: ResultIcon,
    /// What goes to the clipboard when the result is chosen.
    pub copied: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResultIcon {
    /// Names of icons or files, of which the first one that exists counts.
    Named(Vec<String>),
    Picture(Arc<Pixmap>),
}

impl Default for ResultIcon {
    fn default() -> Self {
        Self::Named(Vec::new())
    }
}

/// What one application found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub provider: SearchProvider,
    pub results: Vec<SearchResult>,
    /// How many results there are besides those.
    pub more: usize,
}

pub enum Order {
    Ask {
        number: u64,
        words: Vec<String>,
        providers: Vec<SearchProvider>,
    },
    /// Opens a result, or everything that was found when there is no name of one.
    Open {
        provider: SearchProvider,
        result: Option<String>,
        words: Vec<String>,
        token: String,
    },
}

pub enum Report {
    Answer(u64, Answer),
    /// Every application answered or failed.
    Finished(u64),
}

type Description = HashMap<String, OwnedVariant>;

#[zbus::proxy(interface = "org.gnome.Shell.SearchProvider2")]
trait Results {
    fn get_initial_result_set(&self, words: &[String]) -> zbus::Result<Vec<String>>;
    fn get_result_metas(&self, results: &[String]) -> zbus::Result<Vec<Description>>;
    fn activate_result(&self, result: &str, words: &[String], timestamp: u32) -> zbus::Result<()>;
    fn launch_search(&self, words: &[String], timestamp: u32) -> zbus::Result<()>;
}

/// The same for applications that take tokens to come to the front.
#[zbus::proxy(interface = "org.runome.SearchProvider")]
trait ResultWindows {
    fn activate_result(&self, result: &str, words: &[String], token: &str) -> zbus::Result<()>;
    fn launch_search(&self, words: &[String], token: &str) -> zbus::Result<()>;
}

/// Returns a text without line breaks.
fn text_of(description: &Description, key: &str) -> Option<String> {
    let text = description.get(key)?.downcast_ref::<String>().ok()?;
    let words: Vec<&str> = text.split_whitespace().collect();
    Some(words.join(" ")).filter(|text| !text.is_empty())
}

/// Reads a name as programs write it, which is plain, an address or a list of names.
fn names_from_text(text: &str) -> Vec<String> {
    const LIST_START: &str = ". GThemedIcon ";
    match text.strip_prefix(LIST_START) {
        Some(names) => names.split_whitespace().map(str::to_owned).collect(),
        None => vec![text.strip_prefix("file://").unwrap_or(text).to_owned()],
    }
}

/// Reads an icon that is sent as its kind and its names or address.
fn names_from_parts(value: &Variant) -> Option<Vec<String>> {
    let Variant::Structure(parts) = value else {
        return None;
    };
    let [kind, names] = parts.fields() else {
        return None;
    };
    // The second part can have any type, so it comes wrapped.
    let names = match names {
        Variant::Variant(inner) => inner,
        plain => plain,
    };
    match kind.downcast_ref::<&str>().ok()? {
        "themed" => Vec::<String>::try_from(names.try_clone().ok()?).ok(),
        "file" => names.downcast_ref::<&str>().ok().map(names_from_text),
        _ => None,
    }
}

fn icon_of(description: &mut Description) -> ResultIcon {
    let picture = description
        .remove("icon-data")
        .and_then(|value| ImageData::try_from(value).ok());
    if let Some(picture) = picture.and_then(|data| data.picture()) {
        return ResultIcon::Picture(Arc::new(picture));
    }
    let from_parts = description.get("icon").and_then(|value| names_from_parts(value));
    let from_text = || Some(names_from_text(&text_of(description, "gicon")?));
    ResultIcon::Named(from_parts.or_else(from_text).unwrap_or_default())
}

fn read_result(mut description: Description) -> Option<SearchResult> {
    let copied = description.get("clipboardText");
    let copied = copied.and_then(|text| text.downcast_ref::<String>().ok());
    Some(SearchResult {
        id: description.get("id")?.downcast_ref::<String>().ok()?,
        title: text_of(&description, "name")?,
        text: text_of(&description, "description").unwrap_or_default(),
        copied: copied.filter(|text| !text.is_empty()),
        icon: icon_of(&mut description),
    })
}

async fn ask(bus: &Connection, provider: &SearchProvider, words: &[String]) -> zbus::Result<Answer> {
    let source = ResultsProxy::builder(bus)
        .destination(provider.bus_name.as_str())
        .path(provider.object_path.as_str())
        .build()
        .await?;
    let mut found = source.get_initial_result_set(words).await?;
    let more = found.len().saturating_sub(MAX_ROWS);
    found.truncate(MAX_ROWS);
    let results = if found.is_empty() {
        Vec::new()
    } else {
        source.get_result_metas(&found).await?
    };
    Ok(Answer {
        provider: provider.clone(),
        results: results.into_iter().filter_map(read_result).collect(),
        more,
    })
}

/// Hands results over as they arrive, so that a slow application does not hold back the others.
async fn answer(
    bus: &Connection,
    number: u64,
    words: &[String],
    providers: &[SearchProvider],
    report: &impl Fn(Report),
) {
    Timer::after(TYPING_PAUSE).await;
    let ask_one = |provider| async move {
        ask(bus, provider, words).await.unwrap_or_else(|error| {
            debug!(%error, app = provider.app, "An application has no results");
            Answer {
                provider: provider.clone(),
                ..Answer::default()
            }
        })
    };
    let mut answers: FuturesUnordered<_> = providers.iter().map(ask_one).collect();
    while let Some(answer) = answers.next().await {
        report(Report::Answer(number, answer));
    }
    report(Report::Finished(number));
}

async fn open(
    bus: &Connection,
    provider: &SearchProvider,
    result: Option<&str>,
    words: &[String],
    token: &str,
) -> zbus::Result<()> {
    let (name, path) = (provider.bus_name.as_str(), provider.object_path.as_str());
    if provider.takes_tokens {
        let source = ResultWindowsProxy::builder(bus)
            .destination(name)
            .path(path)
            .build()
            .await?;
        return match result {
            Some(result) => source.activate_result(result, words, token).await,
            None => source.launch_search(words, token).await,
        };
    }
    /// The moment of the choice only matters to programs for X11.
    const NOW: u32 = 0;
    let source = ResultsProxy::builder(bus).destination(name).path(path).build().await?;
    match result {
        Some(result) => source.activate_result(result, words, NOW).await,
        None => source.launch_search(words, NOW).await,
    }
}

/// Follows orders, where a new question replaces the one that is not answered yet.
pub(super) async fn serve(bus: &Connection, mut orders: UnboundedReceiver<Order>, report: impl Fn(Report)) {
    let mut next = orders.next().await;
    while let Some(order) = next {
        next = match order {
            Order::Ask {
                number,
                words,
                providers,
            } => {
                let answering = pin!(answer(bus, number, &words, &providers, &report));
                match select(orders.next(), answering).await {
                    Either::Left((order, _)) => order,
                    Either::Right(((), waiting)) => waiting.await,
                }
            }
            Order::Open {
                provider,
                result,
                words,
                token,
            } => {
                if let Err(error) = open(bus, &provider, result.as_deref(), &words, &token).await {
                    warn!(%error, app = provider.app, "A result cannot be opened");
                }
                orders.next().await
            }
        };
    }
}

pub(super) fn start(orders: UnboundedReceiver<Order>, reports: Sender<Report>, waker: Waker) -> io::Result<()> {
    let work = move || {
        let served = zbus::block_on(async {
            let bus = Builder::session().method_timeout(ANSWER_TIMEOUT).build().await?;
            let report = |report| {
                // The desktop may be about to end, and then nobody needs the results.
                if reports.send(report).is_ok() {
                    waker.wake();
                }
            };
            serve(&bus, orders, report).await;
            Ok::<_, zbus::Error>(())
        });
        if let Err(error) = served {
            warn!(%error, "The search only finds applications");
        }
    };
    thread::Builder::new().name("search".to_owned()).spawn(work).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn description(parts: Vec<(&str, Variant)>) -> Description {
        let owned = |(key, value): (&str, Variant)| {
            let value = OwnedVariant::try_from(value).expect("the value has no file");
            (key.to_owned(), value)
        };
        parts.into_iter().map(owned).collect()
    }

    #[test]
    fn results_need_a_name_and_have_no_line_breaks() {
        let result = read_result(description(vec![
            ("id", "7".into()),
            ("name", "Two\nlines".into()),
            ("description", " Below  it ".into()),
            ("clipboardText", "36".into()),
            ("gicon", ". GThemedIcon text-plain text-x-generic".into()),
        ]));
        let result = result.expect("the description is complete");
        assert_eq!((result.title.as_str(), result.text.as_str()), ("Two lines", "Below it"));
        assert_eq!(result.copied.as_deref(), Some("36"));
        let names = ["text-plain", "text-x-generic"].map(str::to_owned).to_vec();
        assert_eq!(result.icon, ResultIcon::Named(names));
        assert_eq!(read_result(description(vec![("id", "7".into())])), None);
    }

    #[test]
    fn icons_come_as_names_and_as_files() {
        let themed = Variant::from(("themed", Variant::from(vec!["a", "b"])));
        assert_eq!(names_from_parts(&themed), Some(vec!["a".to_owned(), "b".to_owned()]));
        let file = Variant::from(("file", Variant::from("file:///usr/a.png")));
        assert_eq!(names_from_parts(&file), Some(vec!["/usr/a.png".to_owned()]));
        assert_eq!(names_from_parts(&Variant::from(("bytes", Variant::from(1u8)))), None);
        assert_eq!(names_from_text("/usr/b.svg"), ["/usr/b.svg"]);
    }
}
