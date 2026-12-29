//! Differences line by line, for diagrams that are not read further.

use super::{Action, Part, PartKind};

/// Most cells of the comparison table; past it the middle is one block.
const MAX_CELLS: usize = 4_000_000;

pub fn compare(before: &str, after: &str) -> Vec<Part> {
    let a: Vec<&str> = before.split('\n').collect();
    let b: Vec<&str> = after.split('\n').collect();
    let mut parts = Vec::new();
    for (old, new) in changed_blocks(&a, &b) {
        for i in 0..old.len().max(new.len()) {
            let (from, to) = (old.clone().nth(i), new.clone().nth(i));
            let (action, key, name) = match (from, to) {
                (Some(x), Some(y)) => {
                    let name = format!("line {}", y + 1);
                    (Action::Changed, format!("{}-{}", x + 1, y + 1), name)
                }
                (Some(x), None) => {
                    let name = format!("line {} before", x + 1);
                    (Action::Removed, format!("{}-", x + 1), name)
                }
                (None, Some(y)) => (
                    Action::Added,
                    format!("-{}", y + 1),
                    format!("line {}", y + 1),
                ),
                (None, None) => continue,
            };
            let part = Part::new(PartKind::Line, action, &key, name);
            parts.push(part.texts(from.map(|x| a[x]), to.map(|y| b[y])));
        }
    }
    parts
}

type Block = (std::ops::Range<usize>, std::ops::Range<usize>);

/// The blocks between the longest common lines.
fn changed_blocks(a: &[&str], b: &[&str]) -> Vec<Block> {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[start..].iter().rev().zip(b[start..].iter().rev());
    let end = tail.take_while(|(x, y)| x == y).count();
    let (rows, cols) = (a.len() - start - end, b.len() - start - end);
    let whole = (start..start + rows, start..start + cols);
    if rows == 0 || cols == 0 || rows.saturating_mul(cols) > MAX_CELLS {
        return vec![whole];
    }
    // common[i][j]: most lines a[i..] and b[j..] share, in order.
    let width = cols + 1;
    let mut common = vec![0u32; (rows + 1) * width];
    for i in (0..rows).rev() {
        for j in (0..cols).rev() {
            common[i * width + j] = match a[start + i] == b[start + j] {
                true => common[(i + 1) * width + j + 1] + 1,
                false => common[(i + 1) * width + j].max(common[i * width + j + 1]),
            };
        }
    }
    let mut blocks = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut from_i, mut from_j) = (0, 0);
    while i < rows || j < cols {
        if i < rows && j < cols && a[start + i] == b[start + j] {
            if (from_i, from_j) != (i, j) {
                blocks.push((start + from_i..start + i, start + from_j..start + j));
            }
            (i, j) = (i + 1, j + 1);
            (from_i, from_j) = (i, j);
        } else if j == cols
            || (i < rows && common[(i + 1) * width + j] >= common[i * width + j + 1])
        {
            i += 1;
        } else {
            j += 1;
        }
    }
    if (from_i, from_j) != (i, j) {
        blocks.push((start + from_i..start + i, start + from_j..start + j));
    }
    blocks
}
