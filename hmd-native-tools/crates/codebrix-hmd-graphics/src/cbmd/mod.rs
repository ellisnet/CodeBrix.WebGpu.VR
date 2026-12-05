//! The model-data blob ("CBMD", major version 1): the format models cross the boundary in. The
//! managed side loads a glTF model (and decodes its images) and writes the blob; this module
//! reads it, checking every offset, size and reference.

mod model_data_set;
mod reader;
#[cfg(test)]
mod tests;

pub use model_data_set::{BlobModel, BlobTexture, ModelDataFormat, ModelDataSet};
