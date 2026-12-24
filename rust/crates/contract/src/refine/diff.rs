//! As linhas que a proposta tira e põe, para a tela mostrar.

/// Acima disso de pares de linhas não se procuram as comuns (uma proposta tem poucas centenas).
const MAX_CELLS: usize = 2_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffOp {
    Same,
    Added,
    Removed,
    /// Linhas iguais que ficaram de fora; o texto diz quantas.
    Gap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub op: DiffOp,
    pub text: String,
}

fn line(op: DiffOp, text: &str) -> DiffLine {
    DiffLine { op, text: text.to_owned() }
}

pub fn line_diff(before: &str, after: &str) -> Vec<DiffLine> {
    let (before, after) = (before.replace("\r\n", "\n"), after.replace("\r\n", "\n"));
    let a: Vec<&str> = before.split('\n').collect();
    let b: Vec<&str> = after.split('\n').collect();
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    let mut out: Vec<DiffLine> = a[..start].iter().map(|t| line(DiffOp::Same, t)).collect();
    if x.len() * y.len() > MAX_CELLS {
        out.extend(x.iter().map(|t| line(DiffOp::Removed, t)));
        out.extend(y.iter().map(|t| line(DiffOp::Added, t)));
    } else {
        common(x, y, &mut out);
    }
    out.extend(a[a.len() - end..].iter().map(|t| line(DiffOp::Same, t)));
    out
}

/// A maior subsequência comum, percorrida do começo.
fn common(x: &[&str], y: &[&str], out: &mut Vec<DiffLine>) {
    let w = y.len() + 1;
    let mut len = vec![0u32; (x.len() + 1) * w];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            len[i * w + j] = if x[i] == y[j] {
                len[(i + 1) * w + j + 1] + 1
            } else {
                len[(i + 1) * w + j].max(len[i * w + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i] == y[j] {
            out.push(line(DiffOp::Same, x[i]));
            (i, j) = (i + 1, j + 1);
        } else if len[(i + 1) * w + j] >= len[i * w + j + 1] {
            out.push(line(DiffOp::Removed, x[i]));
            i += 1;
        } else {
            out.push(line(DiffOp::Added, y[j]));
            j += 1;
        }
    }
    out.extend(x[i..].iter().map(|t| line(DiffOp::Removed, t)));
    out.extend(y[j..].iter().map(|t| line(DiffOp::Added, t)));
}

/// (acrescentadas, tiradas).
pub fn diff_stats(diff: &[DiffLine]) -> (usize, usize) {
    let count = |op| diff.iter().filter(|l| l.op == op).count();
    (count(DiffOp::Added), count(DiffOp::Removed))
}

/// Só o entorno das mudanças: um trecho igual e longo vira uma linha [`DiffOp::Gap`].
pub fn diff_hunks(diff: &[DiffLine], context: usize) -> Vec<DiffLine> {
    let mut out = Vec::new();
    let mut at = 0;
    for run in diff.chunk_by(|a, b| (a.op == DiffOp::Same) == (b.op == DiffOp::Same)) {
        let head = if at == 0 { 0 } else { context };
        at += run.len();
        let tail = if at == diff.len() { 0 } else { context };
        if run[0].op != DiffOp::Same || run.len() <= head + tail + 1 {
            out.extend_from_slice(run);
            continue;
        }
        out.extend_from_slice(&run[..head]);
        out.push(line(DiffOp::Gap, &format!("{} linhas iguais", run.len() - head - tail)));
        out.extend_from_slice(&run[run.len() - tail..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_changes_stay_and_long_equal_runs_fold() {
        let diff = line_diff("a\nb\nc\nd\ne\nf\nvelha\ng", "a\nb\nc\nd\ne\nf\nnova\ng");
        assert_eq!(diff_stats(&diff), (1, 1));
        let shown: Vec<String> = diff_hunks(&diff, 1).into_iter().map(|l| l.text).collect();
        assert_eq!(shown, ["5 linhas iguais", "f", "velha", "nova", "g"]);
    }
}
