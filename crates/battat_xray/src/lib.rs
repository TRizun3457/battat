pub mod config;

#[cfg(feature = "grpc")]
#[allow(
    clippy::absolute_paths,
    clippy::derive_partial_eq_without_eq,
    clippy::struct_excessive_bools,
    clippy::module_inception,
    clippy::allow_attributes_without_reason,
    reason = "generated protobuf/tonic bindings"
)]
pub mod grpc;

pub mod url;
