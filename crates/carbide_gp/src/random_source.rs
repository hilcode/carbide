use rand::rngs::StdRng;
use rand::seq::{IndexedRandom, SliceRandom};
use rand::{Rng, RngExt, SeedableRng};
use rand_distr::{Distribution, Normal};
use std::ops::RangeInclusive;

/// A seeded source of random numbers, so that an evolution run can be repeated exactly. The sequence for a seed is
/// fixed only for one version of the `rand` crate, which does not promise the algorithm of `StdRng`. It is not meant
/// for cryptography.
#[derive(Debug)]
pub struct RandomSource {
    generator: StdRng,
}

impl RandomSource {
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            generator: StdRng::seed_from_u64(seed),
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.generator.next_u64()
    }

    /// A number below `bound`, which must not be zero.
    pub fn below(&mut self, bound: usize) -> usize {
        assert!(bound > 0, "there is no number below zero");
        self.generator.random_range(0..bound)
    }

    /// A number from 0 up to, but not including, 1.
    pub fn unit_interval(&mut self) -> f64 {
        self.generator.random_range(0.0..1.0)
    }

    /// `true` with the given probability, which must be between 0 and 1.
    pub fn chance(&mut self, probability: f64) -> bool {
        self.generator.random_bool(probability)
    }

    pub fn float_in(&mut self, range: &RangeInclusive<f64>) -> f64 {
        self.generator.random_range(range.clone())
    }

    pub fn integer_in(&mut self, range: &RangeInclusive<i64>) -> i64 {
        self.generator.random_range(range.clone())
    }

    /// A number from a normal distribution with mean 0 and a deviation that is finite and not negative.
    pub fn gaussian(&mut self, deviation: f64) -> f64 {
        Normal::new(0.0, deviation)
            .expect("a deviation that is finite and not negative")
            .sample(&mut self.generator)
    }

    /// The items in random order.
    pub fn shuffled<Item>(&mut self, mut items: Vec<Item>) -> Vec<Item> {
        items.shuffle(&mut self.generator);
        items
    }

    /// One of `items`, or `None` if there are none.
    pub fn choose<'items, Item>(&mut self, items: &'items [Item]) -> Option<&'items Item> {
        items.choose(&mut self.generator)
    }
}

#[cfg(test)]
mod tests {
    use super::RandomSource;

    #[test]
    fn test_the_same_seed_gives_the_same_numbers() {
        let mut first: RandomSource = RandomSource::new(42);
        let mut second: RandomSource = RandomSource::new(42);
        let mut other: RandomSource = RandomSource::new(43);
        let first_numbers: Vec<u64> = (0..5).map(|_: i32| first.next_u64()).collect();
        let second_numbers: Vec<u64> = (0..5).map(|_: i32| second.next_u64()).collect();
        let other_numbers: Vec<u64> = (0..5).map(|_: i32| other.next_u64()).collect();
        assert_eq!(first_numbers, second_numbers);
        assert_ne!(first_numbers, other_numbers);
    }

    #[test]
    fn test_below_stays_below_and_reaches_every_number() {
        let mut source: RandomSource = RandomSource::new(1);
        let mut seen: [bool; 5] = [false; 5];
        for _ in 0..200 {
            seen[source.below(5)] = true;
        }
        assert_eq!(seen, [true; 5]);
        assert_eq!(source.below(1), 0);
    }

    #[test]
    #[should_panic(expected = "no number below zero")]
    fn test_below_zero_panics() {
        RandomSource::new(1).below(0);
    }

    #[test]
    fn test_unit_interval_and_chance() {
        let mut source: RandomSource = RandomSource::new(2);
        for _ in 0..100 {
            let number: f64 = source.unit_interval();
            assert!((0.0..1.0).contains(&number));
        }
        assert!((0..50).all(|_: i32| !source.chance(0.0)));
        assert!((0..50).all(|_: i32| source.chance(1.0)));
    }

    #[test]
    fn test_ranges_are_inclusive_and_may_hold_one_number() {
        let mut source: RandomSource = RandomSource::new(3);
        let mut seen: [bool; 3] = [false; 3];
        for _ in 0..100 {
            let number: i64 = source.integer_in(&(-1..=1));
            seen[(number + 1) as usize] = true;
            let float: f64 = source.float_in(&(-0.5..=0.5));
            assert!((-0.5..=0.5).contains(&float));
        }
        assert_eq!(seen, [true; 3]);
        assert_eq!(source.integer_in(&(7..=7)), 7);
        assert_eq!(source.float_in(&(2.5..=2.5)), 2.5);
        let widest: i64 = source.integer_in(&(i64::MIN..=i64::MAX));
        assert!((i64::MIN..=i64::MAX).contains(&widest));
    }

    #[test]
    fn test_gaussian_is_centered_and_scaled_by_the_deviation() {
        let mut source: RandomSource = RandomSource::new(4);
        let count: usize = 20_000;
        let samples: Vec<f64> = (0..count).map(|_: usize| source.gaussian(2.0)).collect();
        let mean: f64 = samples.iter().sum::<f64>() / count as f64;
        let variance: f64 = samples.iter().map(|sample: &f64| (sample - mean).powi(2)).sum::<f64>() / count as f64;
        assert!(mean.abs() < 0.1, "mean {mean}");
        assert!((variance.sqrt() - 2.0).abs() < 0.1, "deviation {}", variance.sqrt());
        assert_eq!(source.gaussian(0.0), 0.0);
    }

    #[test]
    fn test_shuffled_items_are_a_permutation() {
        let mut source: RandomSource = RandomSource::new(5);
        assert_eq!(source.shuffled(Vec::<usize>::new()), Vec::<usize>::new());
        assert_eq!(source.shuffled(vec![0]), vec![0]);
        let mut many: Vec<usize> = source.shuffled((0..10).collect());
        many.sort_unstable();
        assert_eq!(many, (0..10).collect::<Vec<usize>>());
    }

    #[test]
    fn test_choose_from_zero_one_and_many_items() {
        let mut source: RandomSource = RandomSource::new(6);
        assert_eq!(source.choose::<u8>(&[]), None);
        assert_eq!(source.choose(&[9]), Some(&9));
        assert!([1, 2, 3].contains(source.choose(&[1, 2, 3]).unwrap()));
    }
}
