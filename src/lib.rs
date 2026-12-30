//! The Water compiler: text -> reader tree -> core grammar -> Water IR -> native code.
pub mod ast;
pub mod cimport;
pub mod driver;
pub mod fmt;
pub mod gen;
pub mod ir;
pub mod parser;
pub mod reader;
pub mod types;
