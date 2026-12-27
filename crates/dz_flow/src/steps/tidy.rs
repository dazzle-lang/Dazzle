//! The graph with nothing in it that says nothing: blocks nothing reaches, or that only go on
//! to another, and names no instruction has.

use super::{Block, BlockId, Element, Given, NameId, Op, Path, Step, Steps, Terminator};

pub(super) fn tidy(steps: &mut Steps) {
    skip_empty(steps);
    join_chains(steps);
    renumber_blocks(steps);
    renumber_names(steps);
}

/// Whatever goes to a block that only goes on to another goes there.
fn skip_empty(steps: &mut Steps) {
    let last = |i: usize| {
        let mut at = BlockId(i as u32);
        // A loop with nothing in it goes round for ever: it is left as it is.
        for _ in 0..steps.blocks.len() {
            let b = &steps.blocks[at.index()];
            match b.end {
                Terminator::Jump(next) if b.instrs.is_empty() && next.index() != i => at = next,
                _ => break,
            }
        }
        at
    };
    let to: Vec<BlockId> = (0..steps.blocks.len()).map(last).collect();
    for b in &mut steps.blocks {
        retarget(&mut b.end, |t| to[t.index()]);
    }
    steps.entry = to[steps.entry.index()];
}

fn retarget(end: &mut Terminator, f: impl Fn(BlockId) -> BlockId) {
    match end {
        Terminator::Jump(b) => *b = f(*b),
        Terminator::Branch { yes, no, .. } => {
            *yes = f(*yes);
            *no = f(*no);
        }
        Terminator::Switch { cases, .. } => cases.iter_mut().for_each(|(_, b)| *b = f(*b)),
        Terminator::Return(_) | Terminator::Stop => {}
    }
}

/// The blocks something reaches, each before those it goes to, but for a loop's way back.
fn in_order(steps: &Steps) -> Vec<BlockId> {
    let mut seen = vec![false; steps.blocks.len()];
    let mut out = Vec::new();
    // Each block with how many of its ways have been taken, the last first, so that the first
    // is written next to it.
    let mut stack = vec![(steps.entry, steps.blocks[steps.entry.index()].end.targets())];
    seen[steps.entry.index()] = true;
    while let Some((b, left)) = stack.last_mut() {
        match left.pop() {
            Some(t) if !seen[t.index()] => {
                seen[t.index()] = true;
                stack.push((t, steps.blocks[t.index()].end.targets()));
            }
            Some(_) => {}
            None => {
                out.push(*b);
                stack.pop();
            }
        }
    }
    out.reverse();
    out
}

/// A block one other alone goes on to is the rest of that one.
fn join_chains(steps: &mut Steps) {
    let order = in_order(steps);
    let mut before = vec![0usize; steps.blocks.len()];
    before[steps.entry.index()] += 1;
    for b in &order {
        for t in steps.blocks[b.index()].end.targets() {
            before[t.index()] += 1;
        }
    }
    let mut gone = vec![false; steps.blocks.len()];
    for b in order {
        if gone[b.index()] {
            continue;
        }
        while let Terminator::Jump(next) = steps.blocks[b.index()].end {
            if before[next.index()] != 1 || next == b {
                break;
            }
            let Block { instrs, end } = std::mem::take(&mut steps.blocks[next.index()]);
            gone[next.index()] = true;
            steps.blocks[b.index()].instrs.extend(instrs);
            steps.blocks[b.index()].end = end;
        }
    }
}

fn renumber_blocks(steps: &mut Steps) {
    let order = in_order(steps);
    let mut to = vec![BlockId(0); steps.blocks.len()];
    for (i, b) in order.iter().enumerate() {
        to[b.index()] = BlockId(i as u32);
    }
    let mut old = std::mem::take(&mut steps.blocks);
    for b in &order {
        let mut b = std::mem::take(&mut old[b.index()]);
        retarget(&mut b.end, |t| to[t.index()]);
        steps.blocks.push(b);
    }
    steps.entry = BlockId(0);
}

fn renumber_names(steps: &mut Steps) {
    let mut names = Vec::new();
    let mut old: Vec<_> = std::mem::take(&mut steps.names).into_iter().map(Some).collect();
    let mut to = vec![NameId(0); old.len()];
    let mut new = |n: &mut NameId| {
        let i = n.index();
        if let Some(name) = old[i].take() {
            names.push(name);
            to[i] = NameId(names.len() as u32 - 1);
        }
        *n = to[i];
    };
    let path = |p: &mut Path, new: &mut dyn FnMut(&mut NameId)| {
        new(&mut p.root);
        for s in &mut p.steps {
            if let Step::Element(Element::Name { name, .. }) = s {
                new(name);
            }
        }
    };
    steps.params.iter_mut().for_each(&mut new);
    for b in &mut steps.blocks {
        for i in &mut b.instrs {
            if let Some(Element::Name { name, .. }) = &mut i.index {
                new(name);
            }
            match &mut i.op {
                Op::Borrow { to, place, .. } | Op::Read { to, place, .. } => {
                    path(place, &mut new);
                    new(to);
                }
                Op::Write { place, value, .. } => {
                    new(value);
                    path(place, &mut new);
                }
                Op::Call { to, args, .. } => {
                    args.iter_mut().for_each(&mut new);
                    to.iter_mut().for_each(&mut new);
                }
                Op::Make { to, parts, .. } => {
                    for (_, g) in parts {
                        if let Given::Value(n) = g {
                            new(n);
                        }
                    }
                    new(to);
                }
                Op::End { place, .. } => path(place, &mut new),
                Op::Use { name } => new(name),
                Op::Parallel { .. } => {}
            }
        }
        match &mut b.end {
            Terminator::Branch { on: Some(n), .. } | Terminator::Return(Some(n)) => new(n),
            Terminator::Switch { on, .. } => path(on, &mut new),
            Terminator::Jump(_)
            | Terminator::Branch { on: None, .. }
            | Terminator::Return(None)
            | Terminator::Stop => {}
        }
    }
    steps.names = names;
}
