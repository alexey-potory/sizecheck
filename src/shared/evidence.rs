use super::Rule;

#[derive(Clone, Copy)]
pub struct SizeEvidence<'a> {
    pub path: &'a str,
    pub rule: &'a Rule,
    pub lines: u64,
    pub previous_lines: Option<u64>,
    pub hash: &'a str,
}
