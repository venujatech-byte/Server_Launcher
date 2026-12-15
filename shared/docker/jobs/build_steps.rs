//! Parse and group plain and structured BuildKit job output.

use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Setup,
    Dockerfile,
    Other,
}

#[derive(Default)]
pub(super) struct Step {
    pub(super) name: String,
    pub(super) state: &'static str,
    pub(super) plain_id: Option<String>,
    pub(super) output: String,
    pub(super) time: Option<String>,
    pub(super) started: Option<String>,
}

impl Step {
    fn append(&mut self, line: &str) {
        if !self.output.is_empty() {
            self.output.push('\n');
        }
        self.output.push_str(line);
    }

    fn prefix(&self) -> Option<(&str, &str)> {
        self.name.strip_prefix('[')?.split_once("] ")
    }

    pub(super) fn caption(&self) -> &str {
        self.prefix().map_or(self.name.as_str(), |(prefix, body)| {
            if matches!(prefix, "internal" | "auth") || self.number().is_some() {
                body
            } else {
                &self.name
            }
        })
    }

    pub(super) fn number(&self) -> Option<&str> {
        let (prefix, _) = self.prefix()?;
        let number = prefix.split_whitespace().last()?;
        let (step, count) = number.split_once('/')?;
        (step.parse::<u32>().is_ok() && count.parse::<u32>().is_ok()).then_some(number)
    }

    pub(super) fn group(&self) -> Group {
        if self
            .prefix()
            .is_some_and(|(prefix, _)| matches!(prefix, "internal" | "auth"))
        {
            Group::Setup
        } else if self.number().is_some() || instruction(&self.name).is_some() {
            Group::Dockerfile
        } else {
            Group::Other
        }
    }
}

pub(super) fn instruction(text: &str) -> Option<(&str, &str)> {
    let index = text.find(' ')?;
    let (keyword, remainder) = text.split_at(index);
    matches!(
        keyword,
        "FROM"
            | "RUN"
            | "COPY"
            | "ADD"
            | "WORKDIR"
            | "ENV"
            | "ARG"
            | "LABEL"
            | "USER"
            | "EXPOSE"
            | "CMD"
            | "ENTRYPOINT"
            | "VOLUME"
            | "HEALTHCHECK"
            | "STOPSIGNAL"
            | "SHELL"
            | "ONBUILD"
    )
    .then_some((keyword, remainder))
}

pub(super) fn build_steps(text: &str) -> Vec<Step> {
    const STATES: [&str; 5] = ["Pending", "Running", "Done", "Cached", "Failed"];
    let mut steps: Vec<Step> = Vec::new();
    let mut ids = HashMap::new();
    let mut names: HashMap<&str, usize> = HashMap::new();
    let mut last_failed = None;
    for line in text.lines() {
        // The structured progress formatter puts a failure immediately after its vertex.
        // Other unnumbered lines may be from parallel steps; leave them in Raw.
        let failed = last_failed.take();
        if let Some((state, name)) = line.split_once(" · ").and_then(|(state, name)| {
            STATES.into_iter().find(|known| *known == state).map(|state| (state, name))
        }) {
            let (name, timing) = name
                .rsplit_once('\t')
                .filter(|(_, value)| value.starts_with("Elapsed ") || value.starts_with("Started "))
                .unwrap_or((name, ""));
            let time = timing.strip_prefix("Elapsed ");
            let started = timing.strip_prefix("Started ");
            let index = if let Some(&index) = names.get(name) {
                steps[index].state = state;
                steps[index].time = time.map(str::to_owned).or_else(|| steps[index].time.take());
                steps[index].started = started.map(str::to_owned).or_else(|| steps[index].started.take());
                index
            } else {
                let index = steps.len();
                names.insert(name, index);
                steps.push(Step {
                    name: name.into(),
                    state,
                    time: time.map(str::to_owned),
                    started: started.map(str::to_owned),
                    ..Step::default()
                });
                index
            };
            last_failed = (state == "Failed").then_some(index);
            continue;
        }
        if let Some((id, rest)) = line.strip_prefix('#').and_then(|line| line.split_once(' ')) {
            if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            if let Some(&index) = ids.get(id) {
                let step: &mut Step = &mut steps[index];
                if rest == "CACHED" {
                    step.state = "Cached";
                } else if rest == "DONE" || rest.starts_with("DONE ") {
                    step.state = "Done";
                    step.time = rest.strip_prefix("DONE ").filter(|time| !time.is_empty()).map(str::to_owned);
                } else {
                    if rest.starts_with("ERROR:") {
                        step.state = "Failed";
                    }
                    step.append(rest);
                }
            } else if rest.starts_with('[') {
                ids.insert(id, steps.len());
                names.entry(rest).or_insert(steps.len());
                steps.push(Step {
                    name: rest.into(),
                    state: "Running",
                    plain_id: Some(id.to_owned()),
                    ..Step::default()
                });
            }
        } else if let Some(index) = failed {
            steps[index].append(line);
        }
    }
    steps
}

#[cfg(test)]
#[test]
fn build_steps_group_plain_and_structured_output_with_elapsed_times() {
    let steps = build_steps("#1 [internal] load Dockerfile\n#1 DONE 0.1s\nRunning · [builder 1/2] RUN npm ci\tElapsed 2.0s\nFailed · [builder 1/2] RUN npm ci\nerror from compiler");
    assert_eq!(steps.len(), 2);
    assert!(steps[0].group() == Group::Setup);
    assert_eq!(steps[0].time.as_deref(), Some("0.1s"));
    assert!(steps[1].group() == Group::Dockerfile);
    assert_eq!(steps[1].number(), Some("1/2"));
    assert_eq!(steps[1].caption(), "RUN npm ci");
    assert_eq!(steps[1].state, "Failed");
    assert_eq!(steps[1].time.as_deref(), Some("2.0s"));
    assert_eq!(steps[1].output, "error from compiler");
}

#[cfg(test)]
#[test]
fn structured_update_keeps_distinct_plain_steps_with_the_same_caption() {
    let steps = build_steps("#1 [internal] load config\n#2 [internal] load config\nDone · [internal] load config");
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0].state, "Done");
    assert_eq!(steps[1].state, "Running");
}

#[cfg(test)]
#[test]
fn interleaved_build_log_lines_follow_step_numbers_not_captions() {
    let steps = build_steps("#1 [internal] load config\n#2 [internal] load config\n#1 first\n#2 other\n#1 second\nunattributed\n#2 ERROR: failed\n#1 DONE 0.3s");
    assert_eq!(steps[0].output, "first\nsecond");
    assert_eq!(steps[1].output, "other\nERROR: failed");
    assert_eq!(steps[0].state, "Done");
    assert_eq!(steps[1].state, "Failed");
}
