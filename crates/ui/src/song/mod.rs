//! Bausteine der Song Seite: Demo Projekt, Farben, Spurliste, Spurverwaltung, Zusammenspiel mit
//! der Zeitleiste, Audio und MIDI Import.

pub mod align;
#[cfg(test)]
mod all_slots_tests;
pub mod as_mono;
pub mod asset_peaks;
pub mod big_cells;
pub mod big_row;
#[cfg(test)]
mod big_row_tests;
pub mod bounce;
pub mod chord_edit;
pub mod chord_feed;
pub mod chord_import;
pub mod chord_names;
pub mod clip_lanes;
pub mod clip_load;
pub mod clip_notes;
pub mod colors;
pub mod column_fit;
pub mod comp;
pub mod comp_actions;
pub mod comp_edit;
pub mod comp_guard;
pub mod demo;
pub mod effect_folders;
pub mod effect_menu;
pub mod export;
pub mod families;
pub mod folders;
pub mod freeze;
pub mod import;
pub mod insert_fit;
pub mod inserts;
pub mod lane_rows;
pub mod lane_rows_view;
pub mod latency;
pub mod layer_row;
pub mod layer_view;
pub mod list_header;
#[cfg(test)]
mod list_header_tests;
pub mod loop_takes;
pub mod master_row;
pub mod master_row_view;
pub mod midi_files;
pub mod midi_take;
pub mod new_track;
#[cfg(test)]
mod overview_top_tests;
pub mod pads;
pub mod page_logic;
pub mod peak_levels;
pub mod pitch;
pub mod playhead;
pub mod plugin_choice;
pub mod position_trail;
pub mod publish;
pub mod record_layers;
pub mod record_place;
pub mod record_status;
pub mod record_takes;
pub mod retime;
pub mod row_grip;
pub mod row_menu;
pub mod row_meter;
#[cfg(test)]
mod row_resize_tests;
pub mod row_size;
pub mod row_view;
pub mod send_overlay;
pub mod send_track;
pub mod sends;
pub mod slim_row;
pub mod slot_choice;
#[cfg(test)]
mod slot_choice_tests;
pub mod slot_choice_view;
pub mod slot_host;
#[cfg(test)]
mod slot_label_tests;
#[cfg(test)]
mod slot_strip_tests;
pub mod slot_widgets;
pub mod stems;
pub mod stretch;
pub mod take_rows;
pub mod take_rows_view;
pub mod track_actions;
pub mod track_input;
pub mod track_keys;
pub mod track_layout;
pub mod track_list;
pub mod track_manage_view;
pub mod track_ops;
#[cfg(test)]
mod track_rows_tests;
pub mod track_view;
pub mod track_volume;
pub mod track_volume_view;
pub mod transient_feed;
pub mod warp;
pub mod warp_curve;
pub mod wiring;
