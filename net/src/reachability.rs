//! Osiągalność własnego adresu `.onion`.
//!
//! Testy regresji pokazały, że usługa onion potrafi wyglądać na opublikowaną,
//! a mimo to przez wiele minut nie odpowiadać na połączenia (punkty
//! wprowadzające w sieci Tor przestały działać). Telefon co jakiś czas łączy
//! się więc sam ze sobą przez Tor; gdy to się nie udaje dwa razy z rzędu,
//! publikuje usługę od nowa (ten sam klucz — ten sam adres).
//!
//! Ten moduł to sama reguła decyzji — bez sieci, żeby dało się ją testować.

use std::time::Duration;

/// Pierwsze sprawdzenie po opublikowaniu (deskryptor musi dotrzeć do katalogów).
pub const FIRST_CHECK: Duration = Duration::from_secs(90);
/// Odstęp między sprawdzeniami, gdy wszystko działa.
pub const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);
/// Szybkie powtórzenie po pierwszej porażce (to mógł być pojedynczy zły obwód).
pub const RECHECK_AFTER_FAILURE: Duration = Duration::from_secs(2 * 60);
/// Ile porażek z rzędu oznacza nieosiągalny adres.
pub const FAILURES_TO_RELAUNCH: u32 = 2;
/// Najkrótszy odstęp między kolejnymi ponownymi publikacjami.
pub const MIN_RELAUNCH_GAP: Duration = Duration::from_secs(15 * 60);

/// Co zrobić po sprawdzeniu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Adres osiągalny — następne sprawdzenie za `CHECK_EVERY`.
    Healthy,
    /// Sprawdzić ponownie za podany czas.
    CheckAgain(Duration),
    /// Opublikować usługę od nowa.
    Relaunch,
}

/// Licznik porażek i czas ostatniej ponownej publikacji.
#[derive(Debug, Default)]
pub struct Monitor {
    failures: u32,
    last_relaunch_ms: Option<i64>,
}

impl Monitor {
    /// Wynik sprawdzenia w chwili `now_ms`.
    pub fn record(&mut self, reachable: bool, now_ms: i64) -> Verdict {
        if reachable {
            self.failures = 0;
            return Verdict::Healthy;
        }
        self.failures += 1;
        if self.failures < FAILURES_TO_RELAUNCH {
            return Verdict::CheckAgain(RECHECK_AFTER_FAILURE);
        }
        let gap = MIN_RELAUNCH_GAP.as_millis() as i64;
        if let Some(last) = self.last_relaunch_ms {
            let wait = last + gap - now_ms;
            if wait > 0 {
                // Niedawno publikowaliśmy — nie męczymy sieci; spróbujemy po przerwie.
                return Verdict::CheckAgain(Duration::from_millis(wait as u64));
            }
        }
        self.failures = 0;
        self.last_relaunch_ms = Some(now_ms);
        Verdict::Relaunch
    }

    /// Kolejne porażki z rzędu (do diagnostyki).
    pub fn failures(&self) -> u32 {
        self.failures
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    #[test]
    fn single_failure_is_rechecked_quickly() {
        let mut m = Monitor::default();
        assert_eq!(m.record(true, 0), Verdict::Healthy);
        assert_eq!(
            m.record(false, MIN),
            Verdict::CheckAgain(RECHECK_AFTER_FAILURE)
        );
        // Powtórka się udała — wszystko w porządku, licznik od zera.
        assert_eq!(m.record(true, 3 * MIN), Verdict::Healthy);
        assert_eq!(
            m.record(false, 13 * MIN),
            Verdict::CheckAgain(RECHECK_AFTER_FAILURE)
        );
    }

    #[test]
    fn two_failures_in_a_row_relaunch() {
        let mut m = Monitor::default();
        m.record(false, 0);
        assert_eq!(m.record(false, 2 * MIN), Verdict::Relaunch);
        assert_eq!(m.failures(), 0);
    }

    #[test]
    fn relaunches_are_spaced_out() {
        let mut m = Monitor::default();
        m.record(false, 0);
        assert_eq!(m.record(false, 2 * MIN), Verdict::Relaunch);
        // Po ponownej publikacji nadal źle — ale minęło dopiero kilka minut.
        m.record(false, 4 * MIN);
        assert_eq!(
            m.record(false, 6 * MIN),
            Verdict::CheckAgain(Duration::from_millis((11 * MIN) as u64))
        );
        // Po 15 minutach od poprzedniej — kolejna publikacja.
        assert_eq!(m.record(false, 17 * MIN), Verdict::Relaunch);
    }
}
