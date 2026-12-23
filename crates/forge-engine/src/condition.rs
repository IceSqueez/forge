use crate::error::EngineError;
use std::cmp::Ordering;

use forge_script::{BoundExpression, ConditionEvaluator, EngineConfig, EvaluatorSetup};
use forge_types::ArgStack;

use crate::engine_tunables::EngineTunables;

pub struct ConditionGate {
    evaluator: ConditionEvaluator,
}

impl ConditionGate {
    pub fn new(config: &EngineTunables) -> Self {
        let cfg = EngineConfig {
            op_limit: config.condition_op_limit,
            wall_time_ms: config.condition_wall_time_ms,
        };
        Self {
            evaluator: ConditionEvaluator::new(EvaluatorSetup {
                config: cfg,
                ..EvaluatorSetup::default()
            }),
        }
    }

    pub async fn evaluate_with_args(
        &self,
        condition: &str,
        args: &ArgStack,
    ) -> Result<bool, EngineError> {
        let bound = BoundExpression::bind(condition, args);
        if let Some(verdict) = literal_compare(bound.source()) {
            return Ok(verdict);
        }
        let evaluator = self.evaluator.clone();
        let (outcome, unresolved) = tokio::task::spawn_blocking(move || {
            let outcome = evaluator.eval_bound(&bound);
            (outcome, bound.unresolved().to_vec())
        })
        .await
        .map_err(|_| EngineError::ConditionCanceled)?;
        match outcome {
            Ok(verdict) => Ok(verdict),
            Err(_) if !unresolved.is_empty() => {
                Err(EngineError::UndefinedVariables { names: unresolved })
            }
            Err(e) => Err(EngineError::Script(e)),
        }
    }
}

#[derive(Clone, Copy)]
enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl CmpOp {
    fn satisfied_by(self, ord: Ordering) -> bool {
        match self {
            CmpOp::Eq => ord == Ordering::Equal,
            CmpOp::Ne => ord != Ordering::Equal,
            CmpOp::Lt => ord == Ordering::Less,
            CmpOp::Le => ord != Ordering::Greater,
            CmpOp::Gt => ord == Ordering::Greater,
            CmpOp::Ge => ord != Ordering::Less,
        }
    }

    fn equality(self, eq: bool) -> Option<bool> {
        match self {
            CmpOp::Eq => Some(eq),
            CmpOp::Ne => Some(!eq),
            _ => None,
        }
    }
}

enum Lit {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
}

fn literal_compare(expr: &str) -> Option<bool> {
    let (op_start, op_end, op) = find_operator(expr)?;
    let lhs = parse_literal(&expr[..op_start])?;
    let rhs = parse_literal(&expr[op_end..])?;
    match (lhs, rhs) {
        (Lit::Int(a), Lit::Int(b)) => Some(op.satisfied_by(a.cmp(&b))),
        (Lit::Float(a), Lit::Float(b)) => a.partial_cmp(&b).map(|o| op.satisfied_by(o)),
        (Lit::Bool(a), Lit::Bool(b)) => op.equality(a == b),
        (Lit::Str(a), Lit::Str(b)) => op.equality(a == b),
        _ => None,
    }
}

fn find_operator(expr: &str) -> Option<(usize, usize, CmpOp)> {
    let bytes = expr.as_bytes();
    let mut in_str = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if in_str {
            if c == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match c {
            b'"' => in_str = true,
            b'=' if bytes.get(i + 1) == Some(&b'=') => return Some((i, i + 2, CmpOp::Eq)),
            b'!' if bytes.get(i + 1) == Some(&b'=') => return Some((i, i + 2, CmpOp::Ne)),
            b'<' if bytes.get(i + 1) == Some(&b'=') => return Some((i, i + 2, CmpOp::Le)),
            b'>' if bytes.get(i + 1) == Some(&b'=') => return Some((i, i + 2, CmpOp::Ge)),
            b'<' => return Some((i, i + 1, CmpOp::Lt)),
            b'>' => return Some((i, i + 1, CmpOp::Gt)),
            b'&' | b'|' | b'+' | b'*' | b'/' | b'%' | b'(' | b')' => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_literal(s: &str) -> Option<Lit> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if s == "true" {
        return Some(Lit::Bool(true));
    }
    if s == "false" {
        return Some(Lit::Bool(false));
    }
    if let Some(inner) = s.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        if !inner.contains('"') && !inner.contains('\\') {
            return Some(Lit::Str(inner.to_owned()));
        }
        return None;
    }
    let unsigned = s.strip_prefix('-').unwrap_or(s);
    match unsigned.split_once('.') {
        None if is_digit_run(unsigned) => s.parse::<i64>().ok().map(Lit::Int),
        Some((whole, fraction)) if is_digit_run(whole) && is_digit_run(fraction) => s
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(Lit::Float),
        _ => None,
    }
}

fn is_digit_run(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}
