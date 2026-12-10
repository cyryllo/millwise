//! Wysyłanie linii z liczeniem znaków: w buforze sterownika jest naraz najwyżej
//! [`RX_BUFFER`](crate::grbl::RX_BUFFER) bajtów nieodebranych linii. Każde `ok`
//! albo `error:` zwalnia miejsce najstarszej linii.

use std::collections::VecDeque;

/// Skąd pochodzi wysłana linia — żeby wiedzieć, czyje jest `ok`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Linia programu o podanym numerze (od 0).
    Job(usize),
    /// Polecenie ręczne (konsola, ruch ręczny, zerowanie...).
    Manual,
    /// Odcinek ruchu ciągłego (przycisk trzymany palcem).
    Jog,
}

#[derive(Debug)]
pub struct Streamer {
    capacity: usize,
    used: usize,
    inflight: VecDeque<(usize, Origin)>,
}

impl Streamer {
    pub fn new(capacity: usize) -> Self {
        Streamer { capacity, used: 0, inflight: VecDeque::new() }
    }

    /// Czy linia o tej długości (bez `\n`) zmieści się teraz w buforze.
    /// Linia dłuższa niż cały bufor może iść tylko do pustego bufora.
    pub fn fits(&self, len: usize) -> bool {
        self.inflight.is_empty() || self.used + len + 1 <= self.capacity
    }

    /// Zapisuje wysłaną linię.
    pub fn sent(&mut self, len: usize, origin: Origin) {
        self.used += len + 1;
        self.inflight.push_back((len + 1, origin));
    }

    /// `ok` albo `error:` — zwalnia najstarszą linię i mówi, czyja była.
    pub fn acked(&mut self) -> Option<Origin> {
        let (n, o) = self.inflight.pop_front()?;
        self.used -= n;
        Some(o)
    }

    pub fn is_empty(&self) -> bool {
        self.inflight.is_empty()
    }

    pub fn pending(&self) -> usize {
        self.inflight.len()
    }

    /// Po resecie albo alarmie sterownik czyści bufor — linie nie dostaną `ok`.
    pub fn clear(&mut self) {
        self.inflight.clear();
        self.used = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_characters() {
        let mut s = Streamer::new(20);
        assert!(s.fits(9));
        s.sent(9, Origin::Job(0)); // 10 bajtów z \n
        assert!(s.fits(9));
        s.sent(9, Origin::Job(1)); // 20
        assert!(!s.fits(0));
        assert_eq!(s.acked(), Some(Origin::Job(0)));
        assert!(s.fits(9));
        assert!(!s.fits(10));
        assert_eq!(s.acked(), Some(Origin::Job(1)));
        assert_eq!(s.acked(), None);
        assert!(s.is_empty());
    }

    #[test]
    fn long_line_goes_alone() {
        let mut s = Streamer::new(10);
        assert!(s.fits(50));
        s.sent(50, Origin::Manual);
        assert!(!s.fits(1));
        s.clear();
        assert!(s.fits(5));
    }
}
