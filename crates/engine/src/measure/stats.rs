//! Median, quartiles and the input check (06 §5). Pure calculation.

use super::MetricValue;

/// Quantile `q` (0–1) of sorted values with linear interpolation between
/// the two nearest ranks.
fn quantile(sorted: &[f64], q: f64) -> f64 {
    let position = (sorted.len() - 1) as f64 * q;
    let lower = position.floor() as usize;
    let upper = position.ceil() as usize;
    sorted[lower] + (sorted[upper] - sorted[lower]) * (position - lower as f64)
}

/// Median and quartiles of the samples, `None` without samples.
pub(crate) fn summarise(samples: &[f64]) -> Option<MetricValue> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    Some(MetricValue {
        median: quantile(&sorted, 0.5),
        p25: quantile(&sorted, 0.25),
        p75: quantile(&sorted, 0.75),
    })
}

/// Whether there was mouse or keyboard input after `previous` and up to
/// `now`. All three are `GetTickCount` values, which wrap after 49.7 days.
pub(crate) fn had_input(previous: u32, now: u32, last_input: u32) -> bool {
    now.wrapping_sub(last_input) < now.wrapping_sub(previous)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_and_quartiles_of_an_even_series() {
        let value = summarise(&[4.0, 1.0, 3.0, 2.0]).unwrap();
        assert_eq!(value.median, 2.5);
        assert_eq!(value.p25, 1.75);
        assert_eq!(value.p75, 3.25);
    }

    #[test]
    fn median_ignores_a_single_spike() {
        let mut samples = vec![1.0; 29];
        samples.push(90.0);
        let value = summarise(&samples).unwrap();
        assert_eq!(value.median, 1.0);
        assert_eq!(value.p75, 1.0);
    }

    #[test]
    fn one_sample_and_none() {
        assert_eq!(
            summarise(&[7.0]),
            Some(MetricValue {
                median: 7.0,
                p25: 7.0,
                p75: 7.0
            })
        );
        assert_eq!(summarise(&[]), None);
    }

    #[test]
    fn input_inside_the_second_counts() {
        assert!(had_input(1_000, 2_000, 1_500));
        assert!(had_input(1_000, 2_000, 2_000));
        assert!(!had_input(1_000, 2_000, 1_000));
        assert!(!had_input(1_000, 2_000, 400));
    }

    #[test]
    fn input_check_survives_the_tick_count_wrapping() {
        let previous = u32::MAX - 500;
        let now = previous.wrapping_add(1_000);
        assert!(had_input(previous, now, u32::MAX - 10));
        assert!(had_input(previous, now, 100));
        assert!(!had_input(previous, now, u32::MAX - 600));
    }
}
