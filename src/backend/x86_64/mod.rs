pub(crate) mod asm;
pub(crate) mod codegen;
mod registers;

pub(crate) use registers::width;
pub(crate) use registers::{
    family, float_width_bits, integer_width_bits, is_extended, is_high_byte, is_register,
    is_vector, is_xmm,
};
