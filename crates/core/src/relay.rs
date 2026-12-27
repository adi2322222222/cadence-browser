//! What the relay of a hidden window tells the browser that started it.

use std::fmt;

/// What the relay says, one in each line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelayNews {
    /// How much it knows about the network, and what holds it up.
    Progress { percent: u8, problem: Option<String> },
    /// Connections work from now on, through this port of this computer.
    Open { port: u16 },
    /// It ended, or never started. It doesn't come back by itself.
    Ended { why: String },
}

impl fmt::Display for RelayNews {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let line = |text: &str| text.replace(['\n', '\r'], " ");
        match self {
            Self::Progress { percent, problem } => {
                write!(f, "progress {percent} {}", line(problem.as_deref().unwrap_or_default()))
            }
            Self::Open { port } => write!(f, "open {port}"),
            Self::Ended { why } => write!(f, "ended {}", line(why)),
        }
    }
}

impl RelayNews {
    pub fn read(line: &str) -> Option<Self> {
        let (what, rest) = line.split_once(' ')?;
        Some(match what {
            "progress" => {
                let (percent, problem) = rest.split_once(' ')?;
                let problem = (!problem.is_empty()).then(|| problem.to_owned());
                Self::Progress { percent: percent.parse().ok()?, problem }
            }
            "open" => Self::Open { port: rest.parse().ok()? },
            "ended" => Self::Ended { why: rest.to_owned() },
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_arrive_as_they_were_sent() {
        for news in [
            RelayNews::Progress { percent: 0, problem: None },
            RelayNews::Progress {
                percent: 45,
                problem: Some("no answer from 3 relays".to_owned()),
            },
            RelayNews::Open { port: 50_123 },
            RelayNews::Ended { why: "the folder is read-only".to_owned() },
        ] {
            assert_eq!(RelayNews::read(&news.to_string()), Some(news));
        }
        let two_lines = RelayNews::Ended { why: "one\nopen 80".to_owned() }.to_string();
        assert_eq!(two_lines, "ended one open 80");
        for line in ["", "open", "open 99999", "progress x y", "hello there"] {
            assert_eq!(RelayNews::read(line), None, "{line}");
        }
    }
}
