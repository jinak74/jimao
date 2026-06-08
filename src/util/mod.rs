pub const GAME_STACK_BYTES: usize = 8 << 20;

pub mod ares_launch;
pub mod archive_names;
pub mod base64;
pub mod android_ime;
pub mod kratos_launch;
pub mod npatch_launch;
#[cfg(target_os = "android")]
pub mod lan_network;
pub(crate) mod bit_span;
pub mod case_insensitive_path;
pub mod config;
pub mod direction;
pub mod direction_tables;
pub mod display_insets;
pub mod mod_actions;
pub mod device_identity;
pub mod fixed_math;
pub mod flh_transform;
pub mod fnv;
pub mod folder_picker;
pub mod gzip;
pub mod forked;
pub mod import_status;
pub mod ini_roots;
pub mod ini_writer;
pub mod ra2_launch;
pub mod lcw;
pub mod legacy_crt_rng;
pub mod lepton;
pub mod logging;
pub mod lookup_hash;
pub mod mod_definition;
pub mod mod_package;
pub mod lzo;
pub(crate) mod native_ballistics;
pub mod native_color;
pub(crate) mod native_coord;
pub(crate) mod native_heap;
pub(crate) mod native_quaternion;
pub(crate) mod native_random;
pub mod native_string;
pub mod native_trig;
pub mod native_x87;
pub mod pixel_conversion;
pub mod prefetch;
pub mod platform_dir;
pub mod read_helpers;
pub mod rect;
pub mod retail_pointer_sort;
pub mod retail_trig;
pub mod save_codec;
pub(crate) mod sha1;
pub mod sha256;
pub mod synced;
pub mod single_instance;
pub mod sparse;
pub mod version;

pub(crate) mod state_hasher;

pub mod native_file_time;

pub mod native_file_name;

pub mod native_affine;

pub mod file_system;
pub mod sync;
pub mod mappic;
pub mod thread_stack;
pub mod time;

pub mod debug_checks;
