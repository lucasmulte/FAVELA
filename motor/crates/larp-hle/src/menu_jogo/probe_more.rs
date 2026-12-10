//! More places for the probe (`super::probe`), by hand: what the first run
//! with the player (09/12/2026) left unseen and the rows of ours lean on.
//! Only written to the log; nothing is expected of them.

use super::probe::{Item, Kind};

#[rustfmt::skip]
pub(super) const ITEMS: &[Item] = &[
    // The toggle's destructor (slot 0 of its first table of functions).
    Item { name: "toggle_dtor_body", rva: 0x239f170, kind: Kind::Dump(320) },
    // Slot 0 of the table at +0x48 of a toggle (taken for a destructor).
    Item { name: "toggle_vt9_slot0_body", rva: 0x239f2b0, kind: Kind::Dump(192) },
    // What the change callback goes on to with the value.
    Item { name: "toggle_changed_tail", rva: 0x239f7f0, kind: Kind::Dump(112) },
    Item { name: "toggle_vt0_slot1_body", rva: 0x239f880, kind: Kind::Dump(48) },
    Item { name: "toggle_vt0_slot9_body", rva: 0x239f8f0, kind: Kind::Dump(192) },
    // The function after the section getter (it takes a widget from the title's pool?).
    Item { name: "widget_maker_body", rva: 0x239e1f0, kind: Kind::Dump(512) },
    // A section as found again, and as made.
    Item { name: "section_found_body", rva: 0x239fc50, kind: Kind::Dump(16) },
    Item { name: "section_made_body", rva: 0x239fc60, kind: Kind::Dump(96) },
    // The sections' sorting and the count of one's rows.
    Item { name: "sections_sort_body", rva: 0x239fe20, kind: Kind::Dump(256) },
    Item { name: "section_count_body", rva: 0x23a0820, kind: Kind::Dump(256) },
    // What the builder does to each section's rows before it fills the list anew.
    Item { name: "section_clear_body", rva: 0x22fa620, kind: Kind::Dump(256) },
    // The rest of the list builder.
    Item { name: "list_builder_rest", rva: 0x239d640, kind: Kind::Dump(1024) },
    // The space between the toggle's second and third tables and its first.
    Item { name: "toggle_vt2_rest", rva: 0x61c5e50, kind: Kind::Dump(240) },
    Item { name: "widget_base_vtable", rva: 0x61c6270, kind: Kind::Dump(128) },
    // For the choosers (`super::lists`): the number row's three functions,
    // the helper they publish with and what it calls, the notify, the row's
    // initialiser with the kinds of row, the member row's constructor and
    // state, the rest of desiredFPS's properties, and the other members
    // that could host a chooser.
    Item { name: "uint_commit_body", rva: 0x23a4360, kind: Kind::Dump(0xb0) },
    Item { name: "uint_refresh_body", rva: 0x23a4410, kind: Kind::Dump(0x180) },
    Item { name: "uint_publish_body", rva: 0x23a4590, kind: Kind::Dump(0x100) },
    Item { name: "publish_helper_body", rva: 0x23a38e0, kind: Kind::Dump(0x60) },
    Item { name: "publish_helper_callee", rva: 0x388560, kind: Kind::Dump(0x80) },
    Item { name: "member_notify_body", rva: 0x23a3420, kind: Kind::Dump(0x80) },
    Item { name: "row_init_body", rva: 0x23a4e10, kind: Kind::Dump(0x290) },
    Item { name: "member_row_ctor_body", rva: 0x23a3230, kind: Kind::Dump(0x70) },
    Item { name: "member_row_side_slot0", rva: 0x23a32a0, kind: Kind::Dump(0x40) },
    Item { name: "member_row_state_head", rva: 0x23a36d0, kind: Kind::Dump(0x30) },
    Item { name: "desiredfps_get_rest", rva: 0x3e35ab0, kind: Kind::Dump(0x40) },
    Item { name: "uint_default_constants", rva: 0x615b100, kind: Kind::Dump(0x10) },
    Item { name: "member_type_function", rva: 0x50559f0, kind: Kind::Dump(0x60) },
    Item { name: "metadata_frame_limit_region", rva: 0x6c5a280, kind: Kind::Dump(0x80) },
    Item { name: "provider_tables_more", rva: 0x6558520, kind: Kind::Dump(0xa0) },
    Item { name: "frame_limit_get", rva: 0x3e32fd0, kind: Kind::Dump(0x80) },
    Item { name: "vsync_get", rva: 0x3e32f10, kind: Kind::Dump(0x80) },
    Item { name: "output_index_get", rva: 0x3e33230, kind: Kind::Dump(0x50) },
    Item { name: "adapter_index_get", rva: 0x3e33280, kind: Kind::Dump(0x50) },
    Item { name: "restart_check_body", rva: 0x22448c0, kind: Kind::Dump(0x100) },
    Item { name: "visitor_pop_body", rva: 0x239de90, kind: Kind::Dump(0x20) },
    Item { name: "members_walker_body", rva: 0x231f890, kind: Kind::Dump(0x100) },
];
