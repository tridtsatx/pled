//! Generational handle slab for C-ABI objects passed across the WASM boundary.

/// Slot holding an optional value and a nonzero generation counter.
struct Slot<T> {
    generation: u16,
    value: Option<T>,
}

/// Handle table packing a 16-bit index (low bits) and a 16-bit nonzero generation (high bits).
/// Handle `0` is permanently reserved as the invalid/error sentinel.
pub struct HandleSlab<T> {
    slots: Vec<Slot<T>>,
}

impl<T> HandleSlab<T> {
    pub const fn new() -> Self {
        Self { slots: Vec::new() }
    }

    pub fn insert(&mut self, value: T) -> Option<u32> {
        if let Some((index, slot)) = self
            .slots
            .iter_mut()
            .enumerate()
            .find(|(_, slot)| slot.value.is_none())
        {
            slot.generation = next_generation(slot.generation);
            slot.value = Some(value);
            return pack_handle(index, slot.generation);
        }
        let index = self.slots.len();
        if index > usize::from(u16::MAX) {
            return None;
        }
        let generation = 1;
        self.slots.push(Slot {
            generation,
            value: Some(value),
        });
        pack_handle(index, generation)
    }

    pub fn get_mut(&mut self, handle: u32) -> Option<&mut T> {
        let (index, generation) = unpack_handle(handle)?;
        let slot = self.slots.get_mut(index)?;
        if slot.generation != generation {
            return None;
        }
        slot.value.as_mut()
    }

    pub fn remove(&mut self, handle: u32) -> Option<T> {
        let (index, generation) = unpack_handle(handle)?;
        let slot = self.slots.get_mut(index)?;
        if slot.generation != generation {
            return None;
        }
        slot.value.take()
    }
}

impl<T> Default for HandleSlab<T> {
    fn default() -> Self {
        Self::new()
    }
}

fn next_generation(current: u16) -> u16 {
    current.wrapping_add(1).max(1)
}

fn pack_handle(index: usize, generation: u16) -> Option<u32> {
    let idx = u16::try_from(index).ok()?;
    Some((u32::from(generation) << 16) | u32::from(idx))
}

fn unpack_handle(handle: u32) -> Option<(usize, u16)> {
    let generation = u16::try_from(handle >> 16).ok()?;
    if generation == 0 {
        return None;
    }
    let index = usize::from((handle & 0xffff) as u16);
    Some((index, generation))
}
