use crate::error::{CheckError, CheckErrorKind};
use carbide_ast::FunctionName;
use carbide_parser::Span;
use std::collections::HashMap;

/// A place where one function of the program calls another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CallSite {
    caller: FunctionName,
    callee: FunctionName,
    span: Span,
}

impl CallSite {
    pub(crate) const fn new(caller: FunctionName, callee: FunctionName, span: Span) -> Self {
        Self { caller, callee, span }
    }
}

/// How far the search through the call graph has got with a function.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Progress {
    /// On the path from the function where the search started.
    OnPath,
    /// Every function it calls, directly or indirectly, is known not to lead back to it.
    Finished,
}

/// The calls between the functions of a program.
pub(crate) struct CallGraph;

impl CallGraph {
    /// Fails if some function calls itself, directly or through other functions. `functions` lists every function
    /// of the program, in source order.
    pub(crate) fn reject_cycles(functions: &[FunctionName], call_sites: &[CallSite]) -> Result<(), CheckError> {
        let mut calls_by_caller: HashMap<&FunctionName, Vec<&CallSite>> = HashMap::new();
        for call_site in call_sites {
            calls_by_caller.entry(&call_site.caller).or_default().push(call_site);
        }
        let mut progress: HashMap<&FunctionName, Progress> = HashMap::new();
        for function in functions {
            if !progress.contains_key(function) {
                Self::search_from(function, &calls_by_caller, &mut progress)?;
            }
        }
        Ok(())
    }

    /// Depth-first search that keeps its own stack, so that a long chain of calls cannot overflow the real one.
    fn search_from<'graph>(
        start: &'graph FunctionName,
        calls_by_caller: &HashMap<&'graph FunctionName, Vec<&'graph CallSite>>,
        progress: &mut HashMap<&'graph FunctionName, Progress>,
    ) -> Result<(), CheckError> {
        let mut path: Vec<(&'graph FunctionName, usize)> = vec![(start, 0)];
        progress.insert(start, Progress::OnPath);
        while let Some(&(function, next_call)) = path.last() {
            let calls: &[&CallSite] = calls_by_caller.get(function).map_or(&[], Vec::as_slice);
            let Some(&call_site) = calls.get(next_call) else {
                progress.insert(function, Progress::Finished);
                path.pop();
                continue;
            };
            path.last_mut().expect("the path is not empty").1 += 1;
            match progress.get(&call_site.callee) {
                None => {
                    progress.insert(&call_site.callee, Progress::OnPath);
                    path.push((&call_site.callee, 0));
                }
                Some(Progress::OnPath) => return Err(Self::cycle_error(&path, call_site)),
                Some(Progress::Finished) => {}
            }
        }
        Ok(())
    }

    fn cycle_error(path: &[(&FunctionName, usize)], closing_call: &CallSite) -> CheckError {
        let cycle_start: usize = path
            .iter()
            .position(|(function, _): &(&FunctionName, usize)| **function == closing_call.callee)
            .expect("a function on the path is called");
        let mut names: Vec<String> = path[cycle_start..]
            .iter()
            .map(|(function, _): &(&FunctionName, usize)| format!("`{function}`"))
            .collect();
        names.push(format!("`{}`", closing_call.callee));
        let kind: CheckErrorKind = CheckErrorKind::CallCycle {
            cycle: names.join(" -> "),
        };
        CheckError::new(kind, closing_call.span)
    }
}

#[cfg(test)]
mod tests {
    use super::{CallGraph, CallSite};
    use crate::error::{CheckError, CheckErrorKind};
    use carbide_ast::FunctionName;
    use carbide_parser::{SourcePosition, Span};

    fn site(caller: &str, callee: &str) -> CallSite {
        let position: SourcePosition = SourcePosition::new(1, 1);
        CallSite::new(
            FunctionName::new(caller),
            FunctionName::new(callee),
            Span::new(position, position),
        )
    }

    fn names(texts: &[&str]) -> Vec<FunctionName> {
        texts.iter().map(|text: &&str| FunctionName::new(*text)).collect()
    }

    fn cycle_of(texts: &[&str], sites: &[CallSite]) -> CheckErrorKind {
        CallGraph::reject_cycles(&names(texts), sites)
            .unwrap_err()
            .kind()
            .clone()
    }

    fn cycle(text: &str) -> CheckErrorKind {
        CheckErrorKind::CallCycle {
            cycle: text.to_string(),
        }
    }

    #[test]
    fn test_no_functions_and_no_calls() {
        assert_eq!(CallGraph::reject_cycles(&[], &[]), Ok(()));
        assert_eq!(CallGraph::reject_cycles(&names(&["a", "b"]), &[]), Ok(()));
    }

    #[test]
    fn test_acyclic_calls_including_shared_callees() {
        let sites: Vec<CallSite> = vec![site("a", "b"), site("a", "c"), site("b", "c"), site("c", "d")];
        assert_eq!(CallGraph::reject_cycles(&names(&["a", "b", "c", "d"]), &sites), Ok(()));
    }

    #[test]
    fn test_self_call() {
        assert_eq!(cycle_of(&["a"], &[site("a", "a")]), cycle("`a` -> `a`"));
    }

    #[test]
    fn test_mutual_calls() {
        assert_eq!(
            cycle_of(&["a", "b"], &[site("a", "b"), site("b", "a")]),
            cycle("`a` -> `b` -> `a`")
        );
    }

    #[test]
    fn test_cycle_that_is_reached_through_other_functions() {
        let sites: Vec<CallSite> = vec![site("a", "b"), site("b", "c"), site("c", "d"), site("d", "b")];
        assert_eq!(
            cycle_of(&["a", "b", "c", "d"], &sites),
            cycle("`b` -> `c` -> `d` -> `b`")
        );
    }

    #[test]
    fn test_cycle_is_found_after_finished_functions() {
        let sites: Vec<CallSite> = vec![site("a", "b"), site("c", "b"), site("c", "d"), site("d", "c")];
        assert_eq!(cycle_of(&["a", "b", "c", "d"], &sites), cycle("`c` -> `d` -> `c`"));
    }

    #[test]
    fn test_error_points_at_closing_call() {
        let position: SourcePosition = SourcePosition::new(7, 3);
        let closing: CallSite = CallSite::new(
            FunctionName::new("b"),
            FunctionName::new("a"),
            Span::new(position, position),
        );
        let error: CheckError = CallGraph::reject_cycles(&names(&["a", "b"]), &[site("a", "b"), closing]).unwrap_err();
        assert_eq!(error.span().start(), position);
    }

    #[test]
    fn test_long_chain_does_not_overflow_the_stack() {
        const LENGTH: usize = 100_000;
        let functions: Vec<FunctionName> = (0..LENGTH)
            .map(|index: usize| FunctionName::new(format!("f{index}")))
            .collect();
        let sites: Vec<CallSite> = (1..LENGTH)
            .map(|index: usize| site(&format!("f{}", index - 1), &format!("f{index}")))
            .collect();
        assert_eq!(CallGraph::reject_cycles(&functions, &sites), Ok(()));
    }
}
