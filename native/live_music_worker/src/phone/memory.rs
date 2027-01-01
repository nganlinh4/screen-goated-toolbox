//! What a model remembers, and how it asks for it.

use super::math;

/// Keys and values by head and place.
pub(super) struct Memory {
    heads: usize,
    /// The numbers of one head's key.
    width: usize,
    places: usize,
    keys: Vec<f32>,
    values: Vec<f32>,
}

impl Memory {
    pub(super) fn new(heads: usize, width: usize, places: usize) -> Self {
        let size = heads * width * places;
        Self {
            heads,
            width,
            places,
            keys: vec![0.0; size],
            values: vec![0.0; size],
        }
    }

    /// Keeps the key and value of all heads at `place`, in the place of what was there.
    pub(super) fn keep(&mut self, place: usize, key: &[f32], value: &[f32]) {
        for (numbers, all) in [(key, &mut self.keys), (value, &mut self.values)] {
            for (head, numbers) in numbers.chunks_exact(self.width).enumerate() {
                all[(head * self.places + place) * self.width..][..self.width]
                    .copy_from_slice(numbers);
            }
        }
    }

    /// Answers a question from the first `filled` places. `limit` sees every score first.
    pub(super) fn ask(
        &self,
        question: &[f32],
        filled: usize,
        limit: impl Fn(f32) -> f32,
        answer: &mut [f32],
    ) {
        let mut shares = vec![0.0; filled];
        let size = self.places * self.width;
        for head in 0..self.heads {
            let own = head * self.width..(head + 1) * self.width;
            let question = &question[own.clone()];
            let keys = self.keys[head * size..].chunks_exact(self.width);
            for (share, key) in shares.iter_mut().zip(keys) {
                *share = limit(math::dot(question, key));
            }
            math::softmax(&mut shares);
            let answer = &mut answer[own];
            answer.fill(0.0);
            let values = self.values[head * size..].chunks_exact(self.width);
            for (&share, value) in shares.iter().zip(values) {
                math::add_scaled(answer, value, share);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two heads of 16 numbers, of which the first head's first one is `first` and the
    /// second head's is `second`.
    fn heads(first: f32, second: f32) -> Vec<f32> {
        let mut numbers = vec![0.0; 32];
        (numbers[0], numbers[16]) = (first, second);
        numbers
    }

    #[test]
    fn each_head_gets_the_value_whose_key_fits_its_question() {
        let mut memory = Memory::new(2, 16, 3);
        memory.keep(0, &heads(40.0, 0.0), &heads(1.0, 2.0));
        memory.keep(1, &heads(0.0, 40.0), &heads(3.0, 4.0));
        memory.keep(2, &heads(900.0, 900.0), &heads(5.0, 6.0));
        let mut answer = vec![9.0; 32];
        memory.ask(&heads(1.0, 1.0), 2, |score| score, &mut answer);
        assert_eq!((answer[0], answer[16]), (1.0, 4.0));
        memory.ask(&heads(1.0, 1.0), 3, |score| score, &mut answer);
        assert_eq!((answer[0], answer[16]), (5.0, 6.0));
    }

    #[test]
    fn limited_scores_share_the_answer() {
        let mut memory = Memory::new(1, 16, 2);
        memory.keep(0, &heads(100.0, 0.0)[..16], &[2.0; 16]);
        memory.keep(1, &heads(0.0, 0.0)[..16], &[4.0; 16]);
        let mut answer = vec![0.0; 16];
        memory.ask(&heads(1.0, 0.0)[..16], 2, |_| 0.0, &mut answer);
        assert_eq!(answer, [3.0; 16]);
    }
}
