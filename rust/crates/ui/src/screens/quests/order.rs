//! A ordem em que as etapas são mostradas.

use vesta_contract::quests::Step;

/// Cada etapa depois das que ela espera; no resto, a ordem do plano. Um ciclo não esconde nenhuma.
pub fn by_dependency(steps: &[Step]) -> Vec<&Step> {
    let mut pending: Vec<&Step> = steps.iter().collect();
    let mut placed: Vec<&Step> = Vec::new();
    while !pending.is_empty() {
        let met = |d: &String| placed.iter().any(|s| s.id == *d) || pending.iter().all(|s| s.id != *d);
        let next = pending.iter().position(|s| s.depends_on.iter().all(met));
        placed.push(pending.remove(next.unwrap_or(0)));
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, after: &[&str]) -> Step {
        let depends_on = after.iter().map(|d| d.to_string()).collect();
        Step { id: id.into(), depends_on, ..Default::default() }
    }

    #[test]
    fn a_step_comes_after_what_it_waits_for() {
        let steps = [step("a", &["c"]), step("b", &[]), step("c", &["b"])];
        let ids: Vec<_> = by_dependency(&steps).iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["b", "c", "a"]);
        assert_eq!(by_dependency(&[step("a", &["b"]), step("b", &["a"])]).len(), 2);
    }
}
