mod path;
mod win32;

pub use path::{
    DirectoryLoadError, NETWORK_ROOT_STR, NetworkPathKind, classify_network_path, is_network_path,
    is_network_root, is_unc_share_path, is_virtual_network_path, logical_entry_name,
    logical_parent_path, network_server_name, normalize_user_path,
};
pub(crate) use path::{classify_win32_network_error, virtual_network_paths_equal};
pub use win32::{
    list_network_computers_cancellable, list_server_shares, prompt_network_credentials,
};
