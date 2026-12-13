use crate::emitter::CallSite;

/// What the stack bounds need to know about a compiled function.
pub(crate) struct FunctionDemand {
    local_count: usize,
    peak_temporaries: usize,
    call_sites: Vec<CallSite>,
}

impl FunctionDemand {
    pub(crate) fn new(local_count: usize, peak_temporaries: usize, call_sites: Vec<CallSite>) -> Self {
        Self {
            local_count,
            peak_temporaries,
            call_sites,
        }
    }
}

/// The most values the operand stack holds, and the most calls that are active, while a program runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StackBounds {
    max_stack_size: usize,
    max_call_depth: usize,
}

impl StackBounds {
    pub(crate) fn max_stack_size(&self) -> usize {
        self.max_stack_size
    }

    pub(crate) fn max_call_depth(&self) -> usize {
        self.max_call_depth
    }

    /// Computes the bounds for a program that starts at the function with index `entry_index`.
    ///
    /// Without recursion the call graph is acyclic, so each function needs its bounds computed only once, after the
    /// bounds of the functions that it calls. The stack that a call needs starts at the arguments of the call, which
    /// are the first locals of the callee.
    pub(crate) fn compute(functions: &[FunctionDemand], entry_index: usize) -> Self {
        let mut computed: Vec<Option<StackBounds>> = vec![None; functions.len()];
        Self::compute_function(functions, entry_index, &mut computed)
    }

    fn compute_function(functions: &[FunctionDemand], index: usize, computed: &mut Vec<Option<StackBounds>>) -> Self {
        if let Some(bounds) = computed[index] {
            return bounds;
        }
        let function: &FunctionDemand = &functions[index];
        let mut bounds: StackBounds = StackBounds {
            max_stack_size: function.local_count + function.peak_temporaries,
            max_call_depth: 1,
        };
        for call_site in &function.call_sites {
            let callee: StackBounds = Self::compute_function(functions, call_site.callee_index() as usize, computed);
            let below_callee: usize = function.local_count + call_site.stack_depth_below_arguments();
            bounds.max_stack_size = bounds.max_stack_size.max(below_callee + callee.max_stack_size);
            bounds.max_call_depth = bounds.max_call_depth.max(1 + callee.max_call_depth);
        }
        computed[index] = Some(bounds);
        bounds
    }
}

#[cfg(test)]
mod tests {
    use super::{FunctionDemand, StackBounds};
    use crate::emitter::CallSite;

    #[test]
    fn test_function_without_calls() {
        let functions: Vec<FunctionDemand> = vec![FunctionDemand::new(2, 3, Vec::new())];
        let bounds: StackBounds = StackBounds::compute(&functions, 0);
        assert_eq!(bounds.max_stack_size(), 5);
        assert_eq!(bounds.max_call_depth(), 1);
    }

    #[test]
    fn test_one_call_starts_above_the_locals_and_temporaries_of_the_caller() {
        let functions: Vec<FunctionDemand> = vec![
            FunctionDemand::new(1, 3, vec![CallSite::new(1, 1)]),
            FunctionDemand::new(2, 2, Vec::new()),
        ];
        let bounds: StackBounds = StackBounds::compute(&functions, 0);
        // The callee starts after 1 local and 1 temporary of the caller, and needs 4 itself.
        assert_eq!(bounds.max_stack_size(), 6);
        assert_eq!(bounds.max_call_depth(), 2);
    }

    #[test]
    fn test_the_deepest_and_largest_of_many_calls_count() {
        // Function 0 calls 1 and 2; function 1 calls 2, which makes the longest chain 0 -> 1 -> 2.
        let functions: Vec<FunctionDemand> = vec![
            FunctionDemand::new(0, 1, vec![CallSite::new(1, 0), CallSite::new(2, 0)]),
            FunctionDemand::new(0, 1, vec![CallSite::new(2, 5)]),
            FunctionDemand::new(0, 2, Vec::new()),
        ];
        let bounds: StackBounds = StackBounds::compute(&functions, 0);
        assert_eq!(bounds.max_stack_size(), 7);
        assert_eq!(bounds.max_call_depth(), 3);
    }

    #[test]
    fn test_functions_that_the_entry_cannot_reach_do_not_count() {
        let functions: Vec<FunctionDemand> = vec![
            FunctionDemand::new(0, 1, Vec::new()),
            FunctionDemand::new(100, 100, Vec::new()),
        ];
        assert_eq!(StackBounds::compute(&functions, 0).max_stack_size(), 1);
    }
}
