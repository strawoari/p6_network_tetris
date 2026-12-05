use rand::{SeedableRng, seq::SliceRandom};
use rand_xoshiro::Xoshiro128PlusPlus;

type RngAlgorithm = Xoshiro128PlusPlus;

/// `BagRandomizer<T>` creates a bag randomizer of items of type T. This can
/// be thought of as a bag of items which are drawn without replacement. Once
/// the bag is empty, the bag is refilled with the items initally drawn. This
/// bounds the time between drawing a duplicate item to the total number of
/// items 2 * (#items - 1).
///
/// This struct provides a `cur()` method to get an item from the randomzier.
/// The same item will be returned until it is removed with a `next()` method.
///
/// ```rs
/// let mut randomizer = BagRandomizer::from_parts(1..=3, [4; 16]);
/// let first_item = *randomizer.cur();
/// let same_item = *randomizer.cur();
/// assert_eq!(first_item, same_item);
///
/// randomizer.next();
/// let different_item = *randomizer.cur();
/// assert_ne!(first_item, different_item);
///
/// randomizer.next();
/// let different_item = *randomizer.cur();
/// assert_ne!(first_item, different_item);
/// ```
#[derive(Debug, Clone)]
pub struct BagRandomizer<T> {
    bag: Vec<T>,
    idx: usize,
    rng: RngAlgorithm,
}

impl<T> BagRandomizer<T> {
    /// Creates a `BagRandomizer` from an interator of items to put in the bag
    /// and a seed for the underlying RNG.
    pub fn from_parts(
        bag: impl Iterator<Item = T>,
        seed: <RngAlgorithm as SeedableRng>::Seed,
    ) -> Self {
        let mut rng = RngAlgorithm::from_seed(seed);

        let mut bag: Vec<T> = bag.collect();
        bag.shuffle(&mut rng);

        Self { idx: 0, bag, rng }
    }

    /// Removes the current exposed value in the bag, cycling to the next
    /// random value.
    pub fn next(&mut self) {
        self.idx += 1;
        if self.idx >= self.bag.len() {
            self.bag.shuffle(&mut self.rng);
            self.idx = 0;
        }
    }

    /// Returns the current exposed value in the bag.
    pub fn cur(&self) -> &T {
        &self.bag[self.idx]
    }
}

/// https://docs.rs/rand_core/0.6.4/src/rand_core/lib.rs.html#335-364
pub fn seed_from_u64(mut state: u64) -> [u8; 16] {
    // We use PCG32 to generate a u32 sequence, and copy to the seed
    fn pcg32(state: &mut u64) -> [u8; 4] {
        const MUL: u64 = 6364136223846793005;
        const INC: u64 = 11634580027462260723;

        // We advance the state first (to get away from the input value,
        // in case it has low Hamming Weight).
        *state = state.wrapping_mul(MUL).wrapping_add(INC);
        let state = *state;

        // Use PCG output function with to_le to generate x:
        let xorshifted = (((state >> 18) ^ state) >> 27) as u32;
        let rot = (state >> 59) as u32;
        let x = xorshifted.rotate_right(rot);
        x.to_le_bytes()
    }

    let mut seed = [0; 16];
    let mut iter = seed.as_mut().chunks_exact_mut(4);
    for chunk in &mut iter {
        chunk.copy_from_slice(&pcg32(&mut state));
    }
    let rem = iter.into_remainder();
    if !rem.is_empty() {
        rem.copy_from_slice(&pcg32(&mut state)[..rem.len()]);
    }

    seed
}
