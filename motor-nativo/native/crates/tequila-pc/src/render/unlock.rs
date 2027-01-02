//! FAVELA: Tequila loads here what a player has to make NVIDIA's libraries do more than they offer for a card. This copy loads none of it:
//! the card gets what NVIDIA offers it. (The functions stay, for those who ask.)
pub(super) fn loaded() -> bool {
    false
}

pub(super) fn xemfg_wanted() -> bool {
    false
}

pub(super) fn xemfg_makes() -> bool {
    false
}

pub(super) fn int8_wanted() -> bool {
    false
}

pub(super) fn held_back(_times: u32) {}

pub(super) fn before_the_device() {}

pub(super) fn most(most: u32) -> u32 {
    most
}

pub(super) fn at_work(_each: u32, _offered: u32) -> bool {
    false
}

pub(super) fn proxy() -> bool {
    false
}

/// The most pictures to a frame there may ever be of DLSS's. What the card makes is asked for elsewhere.
pub(super) fn cap() -> u32 {
    super::generate::MOST_BY_DLSS
}

/// Nobody puts another maker's pictures in the place of NVIDIA's here.
pub(crate) fn optiscaler_xefg_active() -> bool {
    false
}

pub(super) fn optiscaler_set_to() -> Option<u32> {
    None
}

pub(super) fn optiscaler_makes_with() -> &'static str {
    "OptiScaler"
}
