//! Which graphics card the screen reader may use. The host picks the runtime to
//! download by this, and the worker picks the same card.

use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};

/// Reading a screen takes 4.5 to 6.3 GB on a card that has it. Smaller cards would keep
/// swapping with main memory, and integrated graphics, which report little memory of
/// their own, are slower than the processor at this work.
const ENOUGH_MEMORY: u64 = 5_500_000_000;

/// The position of the graphics card with the most memory of its own.
pub fn roomiest() -> u32 {
    pick(&memory().unwrap_or_default()).map_or(0, |(card, _)| card)
}

/// Whether a graphics card here has room for the reader.
pub fn has_room() -> bool {
    fits(&memory().unwrap_or_default())
}

fn fits(cards: &[u64]) -> bool {
    pick(cards).is_some_and(|(_, memory)| memory >= ENOUGH_MEMORY)
}

fn memory() -> windows::core::Result<Vec<u64>> {
    // SAFETY: Plain COM calls on objects that live for the whole scope.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut cards = Vec::new();
        while let Ok(adapter) = factory.EnumAdapters1(cards.len() as u32) {
            let description = adapter.GetDesc1()?;
            let software = description.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
            cards.push(if software {
                0
            } else {
                description.DedicatedVideoMemory as u64
            });
        }
        Ok(cards)
    }
}

/// The card with the most memory, the first of equals, and its memory.
fn pick(cards: &[u64]) -> Option<(u32, u64)> {
    (0_u32..)
        .zip(cards.iter().copied())
        .max_by_key(|&(card, memory)| (memory, std::cmp::Reverse(card)))
}

#[cfg(test)]
mod tests {
    use super::*;
    const GB: u64 = 1 << 30;

    #[test]
    fn a_laptop_uses_its_graphics_card_even_when_the_integrated_one_comes_first() {
        assert_eq!(pick(&[GB / 8, 8 * GB, 0]), Some((1, 8 * GB)));
    }

    #[test]
    fn the_first_of_two_equal_cards_wins() {
        assert_eq!(pick(&[8 * GB, 8 * GB]), Some((0, 8 * GB)));
    }

    #[test]
    fn a_six_gigabyte_card_has_room_and_a_four_gigabyte_card_does_not() {
        // Cards report a little less than what is printed on the box.
        assert!(fits(&[GB / 8, 6 * GB - GB / 4]));
        assert!(!fits(&[GB / 8, 4 * GB]));
        assert!(!fits(&[]));
    }

    #[test]
    fn cards_can_be_listed() {
        memory().unwrap();
    }
}
