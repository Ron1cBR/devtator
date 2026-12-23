//! Como os terminais da sessão dividem o espaço deles: uma árvore em que cada ponta é um terminal e
//! cada nó é uma divisão.

use ratatui::layout::{Position, Rect};

use crate::term::Term;

pub type Id = u32;

/// O menor espaço de um terminal, já com a coluna de margem.
const MIN: (u16, u16) = (11, 3);
const HALF: f32 = 0.5;

/// De que jeito dividir.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cut {
    /// Um ao lado do outro.
    Side,
    /// Um embaixo do outro.
    Below,
}

#[derive(Clone, Debug)]
enum Tree {
    Leaf(Id),
    Split { cut: Cut, at: f32, parts: Box<(Tree, Tree)> },
}

/// A linha entre dois lados de uma divisão.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Line {
    pub cut: Cut,
    pub rect: Rect,
    /// A área que ela divide.
    whole: Rect,
}

impl Line {
    /// Que parte da área fica antes da linha, se ela for arrastada até (x, y).
    pub fn at(&self, x: u16, y: u16) -> f32 {
        let (pos, start, len) = match self.cut {
            Cut::Side => (x, self.whole.x, self.whole.width),
            Cut::Below => (y, self.whole.y, self.whole.height),
        };
        (pos.saturating_sub(start) as f32 / len.saturating_sub(1).max(1) as f32).min(1.0)
    }
}

/// Onde ficou cada terminal e cada linha. A posição de uma linha na lista é o número dela.
#[derive(Default, Debug)]
pub struct Place {
    pub panes: Vec<(Id, Rect)>,
    pub lines: Vec<Line>,
}

impl Place {
    /// A área de um terminal, sem a margem.
    pub fn pane(&self, id: Id) -> Option<Rect> {
        let area = self.panes.iter().find(|p| p.0 == id)?.1;
        (area.height > 0 && area.width > 1).then(|| Rect { x: area.x + 1, width: area.width - 1, ..area })
    }

    pub fn at(&self, at: Position) -> Option<Id> {
        self.panes.iter().find(|p| p.1.contains(at)).map(|p| p.0)
    }

    /// A linha em `at`. `press`: a linha em pé aceita também a margem à direita dela.
    pub fn line_at(&self, at: Position, press: bool) -> Option<usize> {
        self.lines.iter().position(|line| {
            let wide = (press && line.cut == Cut::Side) as u16;
            Rect { width: line.rect.width + wide, ..line.rect }.contains(at)
        })
    }
}

impl Tree {
    fn min(&self) -> (u16, u16) {
        match self {
            Self::Leaf(_) => MIN,
            Self::Split { cut, parts, .. } => {
                let (a, b) = (parts.0.min(), parts.1.min());
                match cut {
                    Cut::Side => (a.0 + 1 + b.0, a.1.max(b.1)),
                    Cut::Below => (a.0.max(b.0), a.1 + 1 + b.1),
                }
            }
        }
    }

    fn fits(&self, area: Rect) -> bool {
        let (w, h) = self.min();
        w <= area.width && h <= area.height
    }

    /// Só vale se `fits`.
    fn place(&self, area: Rect, out: &mut Place) {
        let (cut, at, parts) = match self {
            Self::Leaf(id) => return out.panes.push((*id, area)),
            Self::Split { cut, at, parts } => (*cut, *at, parts),
        };
        let (a, b) = (parts.0.min(), parts.1.min());
        let first = |len: u16, a: u16, b: u16| (((len - 1) as f32 * at).round() as u16).clamp(a, len - 1 - b);
        let (one, rect, two) = match cut {
            Cut::Side => {
                let w = first(area.width, a.0, b.0);
                let x = area.x + w;
                (Rect { width: w, ..area }, Rect { x, width: 1, ..area }, Rect { x: x + 1, width: area.width - w - 1, ..area })
            }
            Cut::Below => {
                let h = first(area.height, a.1, b.1);
                let y = area.y + h;
                (Rect { height: h, ..area }, Rect { y, height: 1, ..area }, Rect { y: y + 1, height: area.height - h - 1, ..area })
            }
        };
        out.lines.push(Line { cut, rect, whole: area });
        parts.0.place(one, out);
        parts.1.place(two, out);
    }

    /// A divisão de número `n`, na mesma ordem do `place`.
    fn split_mut(&mut self, n: &mut usize) -> Option<&mut f32> {
        let Self::Split { at, parts, .. } = self else { return None };
        if *n == 0 {
            return Some(at);
        }
        *n -= 1;
        let parts = &mut **parts;
        match parts.0.split_mut(n) {
            None => parts.1.split_mut(n),
            found => found,
        }
    }

    fn split(&mut self, id: Id, new: Id, cut: Cut) {
        match self {
            Self::Leaf(leaf) if *leaf == id => {
                *self = Self::Split { cut, at: HALF, parts: Box::new((Self::Leaf(id), Self::Leaf(new))) };
            }
            Self::Leaf(_) => {}
            Self::Split { parts, .. } => {
                parts.0.split(id, new, cut);
                parts.1.split(id, new, cut);
            }
        }
    }

    fn leaves(&self, out: &mut Vec<Id>) {
        match self {
            Self::Leaf(id) => out.push(*id),
            Self::Split { parts, .. } => {
                parts.0.leaves(out);
                parts.1.leaves(out);
            }
        }
    }

    /// Tira um terminal: o outro lado da divisão ocupa o espaço. Devolve quem ficou ao lado.
    fn remove(&mut self, id: Id) -> Option<Id> {
        let Self::Split { parts, .. } = self else { return None };
        let is = |tree: &Tree| matches!(tree, Self::Leaf(leaf) if *leaf == id);
        let rest = match (is(&parts.0), is(&parts.1)) {
            (true, _) => &mut parts.1,
            (_, true) => &mut parts.0,
            _ => return parts.0.remove(id).or_else(|| parts.1.remove(id)),
        };
        *self = std::mem::replace(rest, Self::Leaf(id));
        let mut near = Vec::new();
        self.leaves(&mut near);
        near.first().copied()
    }
}

/// Os terminais da sessão. Nunca fica vazio: sem nenhum, quem usa guarda um `None`.
pub struct Shells {
    terms: Vec<(Id, Term)>,
    tree: Tree,
    /// O último que ficou com o teclado.
    pub active: Id,
    /// Só o `active` aparece, na área toda.
    pub zoom: bool,
    last: Id,
}

impl Shells {
    pub fn new(term: Term) -> Self {
        Self { terms: vec![(0, term)], tree: Tree::Leaf(0), active: 0, zoom: false, last: 0 }
    }

    pub fn get(&self, id: Id) -> Option<&Term> {
        self.terms.iter().find(|t| t.0 == id).map(|t| &t.1)
    }

    pub fn get_mut(&mut self, id: Id) -> Option<&mut Term> {
        self.terms.iter_mut().find(|t| t.0 == id).map(|t| &mut t.1)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Id, &Term)> {
        self.terms.iter().map(|t| (t.0, &t.1))
    }

    pub fn len(&self) -> usize {
        self.terms.len()
    }

    /// Tem algo rodando em algum deles?
    pub fn busy(&self) -> bool {
        self.terms.iter().any(|t| t.1.busy())
    }

    pub fn place(&self, area: Rect) -> Place {
        let mut out = Place::default();
        // sem espaço para todos, aparece só o que está com o teclado
        match self.zoom || !self.tree.fits(area) {
            true => out.panes.push((self.active, area)),
            false => self.tree.place(area, &mut out),
        }
        out
    }

    /// Dá para dividir `id` e ainda caber tudo em `area`?
    pub fn can_split(&self, id: Id, cut: Cut, area: Rect) -> bool {
        let mut tree = self.tree.clone();
        tree.split(id, Id::MAX, cut);
        tree.fits(area)
    }

    /// Põe `term` ao lado ou embaixo de `id`.
    pub fn split(&mut self, id: Id, cut: Cut, term: Term) -> Id {
        self.last += 1;
        self.tree.split(id, self.last, cut);
        self.terms.push((self.last, term));
        self.zoom = false;
        self.last
    }

    /// Muda a proporção da divisão de número `line`.
    pub fn drag(&mut self, mut line: usize, at: f32) {
        if let Some(split) = self.tree.split_mut(&mut line) {
            *split = at;
        }
    }

    pub fn halve(&mut self, line: usize) {
        self.drag(line, HALF);
    }

    /// O terminal depois do `active`, na ordem da tela.
    pub fn next(&self) -> Id {
        let mut all = Vec::new();
        self.tree.leaves(&mut all);
        let at = all.iter().position(|id| *id == self.active).unwrap_or(0);
        all[(at + 1) % all.len()]
    }

    /// Quem fica com o espaço de `id`, que sai da tela. None se ele é o último.
    pub fn leave(&mut self, id: Id) -> Option<Id> {
        let near = self.tree.remove(id)?;
        self.zoom = false;
        if self.active == id {
            self.active = near;
        }
        Some(near)
    }

    /// Entrega o terminal que já saiu da tela.
    pub fn take(&mut self, id: Id) -> Option<Term> {
        let at = self.terms.iter().position(|t| t.0 == id)?;
        Some(self.terms.remove(at).1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cada célula é de um terminal ou de uma linha, e de um só.
    fn check(tree: &Tree, area: Rect) -> Place {
        let mut place = Place::default();
        tree.place(area, &mut place);
        let rects: Vec<Rect> = place.panes.iter().map(|p| p.1).chain(place.lines.iter().map(|l| l.rect)).collect();
        for at in area.positions() {
            assert_eq!(rects.iter().filter(|r| r.contains(at)).count(), 1, "{at:?} {tree:?}");
        }
        assert!(place.panes.iter().all(|p| p.1.width >= MIN.0 && p.1.height >= MIN.1), "{place:?}");
        place
    }

    #[test]
    fn dividir_e_fechar_quinze() {
        let area = Rect::new(5, 2, 120, 50);
        for order in [1, 2, 4, 7, 11, 13] {
            let mut tree = Tree::Leaf(0);
            for new in 1..15 {
                tree.split(new * order % new, new, if new % 2 == 0 { Cut::Side } else { Cut::Below });
                assert!(tree.fits(area), "{tree:?}");
                let place = check(&tree, area);
                assert_eq!((place.panes.len(), place.lines.len()), (new as usize + 1, new as usize));
            }
            // cada linha muda a própria divisão, e nas pontas ninguém some
            for n in 0..14 {
                for at in [0.0, 1.0, 0.3] {
                    *tree.split_mut(&mut { n }).unwrap() = at;
                    check(&tree, area);
                }
            }
            assert!(tree.split_mut(&mut 14).is_none());
            for i in 0..14 {
                let id = i * order % 15;
                let near = tree.remove(id).unwrap();
                let place = check(&tree, area);
                assert!(place.panes.len() == 14 - i as usize && place.at(area.as_position()).is_some());
                assert!(place.panes.iter().any(|p| p.0 == near) && place.panes.iter().all(|p| p.0 != id));
            }
            assert!(matches!(tree, Tree::Leaf(_)));
            assert_eq!(tree.remove(14 * order % 15), None);
        }
    }

    #[test]
    fn a_linha_fica_embaixo_do_ponteiro() {
        let area = Rect::new(10, 5, 80, 30);
        let mut tree = Tree::Leaf(0);
        tree.split(0, 1, Cut::Side);
        tree.split(1, 2, Cut::Below);
        for (n, x, y) in [(0, 40, 0), (0, 60, 0), (1, 0, 12), (1, 0, 25)] {
            let line = check(&tree, area).lines[n];
            *tree.split_mut(&mut { n }).unwrap() = line.at(x, y);
            let rect = check(&tree, area).lines[n].rect;
            assert_eq!(if n == 0 { rect.x } else { rect.y }, x.max(y));
        }
        let place = check(&tree, area);
        let line = place.lines[0].rect;
        assert_eq!(place.line_at((line.x + 1, 6).into(), true), Some(0));
        assert_eq!(place.line_at((line.x + 1, 6).into(), false), None);
        assert_eq!(place.line_at((line.x - 1, 6).into(), true), None); // é texto do vizinho
        assert_eq!(place.pane(0), Some(Rect { x: 11, width: line.x - 11, ..area }));
    }
}
