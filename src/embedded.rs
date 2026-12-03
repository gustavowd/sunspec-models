//! Allocation-free SunSpec models and Modbus register access.
use core::fmt;

pub const SUNSPEC_INIT_ADDR: u16 = 40000;
const SIGNATURE: [u16; 2] = [0x5375, 0x6e53];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    LengthOverflow,
    InvalidAddress,
    BufferTooSmall,
    PartialPoint,
    ReadOnlyPoint(&'static str),
    InvalidString(&'static str),
    InvalidLayout(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthOverflow => write!(f, "model or address space exceeds the Modbus limit"),
            Self::InvalidAddress => write!(f, "register address is outside a model"),
            Self::BufferTooSmall => write!(f, "register buffer is too small"),
            Self::PartialPoint => write!(f, "write must contain complete points"),
            Self::ReadOnlyPoint(name) => write!(f, "point {name} is read-only"),
            Self::InvalidString(name) => write!(f, "invalid or oversized string for point {name}"),
            Self::InvalidLayout(name) => write!(f, "invalid register layout for point {name}"),
        }
    }
}

impl core::error::Error for Error {}

#[derive(Debug, Clone, Copy)]
pub struct PointInfo {
    pub name: &'static str,
    pub offset: usize,
    pub length: usize,
    pub writable: bool,
    pub mandatory: Option<bool>,
    pub sunspec_type: Option<&'static str>,
}

trait RegisterValue {
    fn validate(&self, info: PointInfo) -> Result<(), Error>;
    fn word(&self, index: usize) -> u16;
    fn validate_write(&self, info: PointInfo, registers: &[u16]) -> Result<(), Error>;
    fn write(&mut self, registers: &[u16]);
}

macro_rules! number {
    ($($t:ty),*) => {$(
        impl RegisterValue for $t {
            fn validate(&self, info: PointInfo) -> Result<(), Error> {
                if core::mem::size_of::<Self>() != info.length * 2 {
                    return Err(Error::InvalidLayout(info.name));
                }
                Ok(())
            }
            fn word(&self, index: usize) -> u16 {
                let bytes = self.to_be_bytes();
                u16::from_be_bytes([bytes[index * 2], bytes[index * 2 + 1]])
            }
            fn validate_write(&self, info: PointInfo, registers: &[u16]) -> Result<(), Error> {
                self.validate(info)?;
                if registers.len() != info.length {
                    return Err(Error::InvalidLayout(info.name));
                }
                Ok(())
            }
            fn write(&mut self, registers: &[u16]) {
                let mut bytes = [0; core::mem::size_of::<Self>()];
                for (chunk, register) in bytes.chunks_exact_mut(2).zip(registers) {
                    chunk.copy_from_slice(&register.to_be_bytes());
                }
                *self = Self::from_be_bytes(bytes);
            }
        }
    )*};
}
number!(u16, u32, u64, u128, i16, i32, i64, f32);

impl RegisterValue for [u8; 6] {
    fn validate(&self, info: PointInfo) -> Result<(), Error> {
        if info.length != 3 {
            return Err(Error::InvalidLayout(info.name));
        }
        Ok(())
    }
    fn word(&self, index: usize) -> u16 {
        u16::from_be_bytes([self[index * 2], self[index * 2 + 1]])
    }
    fn validate_write(&self, info: PointInfo, registers: &[u16]) -> Result<(), Error> {
        self.validate(info)?;
        if registers.len() != 3 {
            return Err(Error::InvalidLayout(info.name));
        }
        Ok(())
    }
    fn write(&mut self, registers: &[u16]) {
        for (bytes, register) in self.chunks_exact_mut(2).zip(registers) {
            bytes.copy_from_slice(&register.to_be_bytes());
        }
    }
}

fn string_bytes<const N: usize>(
    info: PointInfo,
    registers: &[u16],
) -> Result<heapless::Vec<u8, N>, Error> {
    let mut bytes = heapless::Vec::new();
    for register in registers {
        bytes
            .extend_from_slice(&register.to_be_bytes())
            .map_err(|_| Error::InvalidString(info.name))?;
    }
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    if bytes.contains(&0) || core::str::from_utf8(&bytes).is_err() {
        return Err(Error::InvalidString(info.name));
    }
    Ok(bytes)
}

impl<const N: usize> RegisterValue for heapless::String<N> {
    fn validate(&self, info: PointInfo) -> Result<(), Error> {
        if self.len() > info.length * 2 || self.as_bytes().contains(&0) {
            return Err(Error::InvalidString(info.name));
        }
        Ok(())
    }
    fn word(&self, index: usize) -> u16 {
        let bytes = self.as_bytes();
        u16::from_be_bytes([
            bytes.get(index * 2).copied().unwrap_or(0),
            bytes.get(index * 2 + 1).copied().unwrap_or(0),
        ])
    }
    fn validate_write(&self, info: PointInfo, registers: &[u16]) -> Result<(), Error> {
        if registers.len() != info.length {
            return Err(Error::InvalidLayout(info.name));
        }
        string_bytes::<N>(info, registers)?;
        Ok(())
    }
    fn write(&mut self, registers: &[u16]) {
        let info = PointInfo {
            name: "",
            offset: 0,
            length: registers.len(),
            writable: true,
            mandatory: None,
            sunspec_type: None,
        };
        let bytes = string_bytes::<N>(info, registers).expect("validated string");
        let text = core::str::from_utf8(&bytes).expect("validated UTF-8");
        self.clear();
        self.push_str(text).expect("validated string capacity");
    }
}

trait ModelData {
    fn number(&self) -> u16;
    fn update_flag(&self) -> bool;
    fn set_update_flag(&mut self, update: bool);
    fn length(&self) -> Result<u16, Error>;
    fn visit(&self, f: &mut dyn FnMut(PointInfo, &dyn RegisterValue));
    fn visit_mut(&mut self, f: &mut dyn FnMut(PointInfo, &mut dyn RegisterValue));
}

include!(concat!(env!("OUT_DIR"), "/typed_models.rs"));

/// A model that can be stored behind a reference without allocating.
pub trait Model {
    fn number(&self) -> u16;
    fn is_update(&self) -> bool;
    fn set_update(&mut self, update: bool);
    /// Model length including its two-register header.
    fn register_count(&self) -> Result<usize, Error>;
    fn point_info(&self, visitor: &mut dyn FnMut(PointInfo)) -> Result<(), Error>;
    fn to_registers(&self, output: &mut [u16]) -> Result<usize, Error>;
    fn read_registers(&self, offset: usize, output: &mut [u16]) -> Result<(), Error>;
    fn write_registers(&mut self, offset: usize, registers: &[u16]) -> Result<(), Error>;
}

fn validate_layout<T: ModelData>(model: &T) -> Result<usize, Error> {
    let length = usize::from(model.length()?) + 2;
    let mut result = Ok(());
    // The generator visits points in offset order, including repeating blocks.
    let mut previous_end = 2;
    model.visit(&mut |info, value| {
        if result.is_err() {
            return;
        }
        result = (|| {
            let end = info
                .offset
                .checked_add(info.length)
                .ok_or(Error::LengthOverflow)?;
            if info.offset < previous_end || end > length {
                return Err(Error::InvalidLayout(info.name));
            }
            value.validate(info)?;
            previous_end = end;
            Ok(())
        })();
    });
    result.map(|()| length)
}

impl<T: ModelData> Model for T {
    fn number(&self) -> u16 {
        ModelData::number(self)
    }

    fn is_update(&self) -> bool {
        ModelData::update_flag(self)
    }

    fn set_update(&mut self, update: bool) {
        ModelData::set_update_flag(self, update);
    }

    fn register_count(&self) -> Result<usize, Error> {
        validate_layout(self)
    }

    fn point_info(&self, visitor: &mut dyn FnMut(PointInfo)) -> Result<(), Error> {
        validate_layout(self)?;
        self.visit(&mut |info, _| visitor(info));
        Ok(())
    }

    fn to_registers(&self, output: &mut [u16]) -> Result<usize, Error> {
        let count = validate_layout(self)?;
        if output.len() < count {
            return Err(Error::BufferTooSmall);
        }
        self.read_registers(0, &mut output[..count])?;
        Ok(count)
    }

    fn read_registers(&self, offset: usize, output: &mut [u16]) -> Result<(), Error> {
        let count = validate_layout(self)?;
        let end = offset
            .checked_add(output.len())
            .ok_or(Error::LengthOverflow)?;
        if output.is_empty() || end > count {
            return Err(Error::InvalidAddress);
        }
        output.fill(0);
        if offset == 0 {
            output[0] = ModelData::number(self);
        }
        if offset <= 1 && end > 1 {
            output[1 - offset] = (count - 2) as u16;
        }
        self.visit(&mut |info, value| {
            let start = info.offset.max(offset);
            let stop = (info.offset + info.length).min(end);
            for position in start..stop {
                output[position - offset] = value.word(position - info.offset);
            }
        });
        Ok(())
    }

    fn write_registers(&mut self, offset: usize, registers: &[u16]) -> Result<(), Error> {
        let count = validate_layout(self)?;
        let end = offset
            .checked_add(registers.len())
            .ok_or(Error::LengthOverflow)?;
        if registers.is_empty() || end > count {
            return Err(Error::InvalidAddress);
        }
        // Validate every affected point before modifying any of them.
        let mut covered = 0;
        let mut result = Ok(());
        self.visit(&mut |info, value| {
            if result.is_err() || info.offset >= end || info.offset + info.length <= offset {
                return;
            }
            result = (|| {
                let point_end = info.offset + info.length;
                if info.offset < offset || point_end > end {
                    return Err(Error::PartialPoint);
                }
                if !info.writable {
                    return Err(Error::ReadOnlyPoint(info.name));
                }
                value.validate_write(info, &registers[info.offset - offset..point_end - offset])?;
                covered += info.length;
                Ok(())
            })();
        });
        result?;
        if covered != registers.len() {
            return Err(Error::InvalidAddress);
        }
        self.visit_mut(&mut |info, value| {
            let point_end = info.offset + info.length;
            if info.offset >= offset && point_end <= end {
                value.write(&registers[info.offset - offset..point_end - offset]);
            }
        });
        Ok(())
    }
}

/// An ordered collection of borrowed models.
///
/// ```
/// use sunspec_models::models::{Model, Model1, Model160, Model160Block, Models};
///
/// let mut common = Model1::default();
/// common.mn.push_str("Manufacturer").unwrap();
/// let mut mppt = Model160::<2>::default();
/// mppt.blocks.push(Model160Block { dca: 125, ..Default::default() }).unwrap();
/// let mut entries: [&mut dyn Model; 2] = [&mut common, &mut mppt];
/// let models = Models { models: &mut entries };
/// let mut response = [0u16; 4];
/// models.read_registers(40000, &mut response)?;
/// assert_eq!(&response[..2], &[0x5375, 0x6e53]);
/// # Ok::<(), sunspec_models::models::Error>(())
/// ```
pub struct Models<'a> {
    pub models: &'a mut [&'a mut dyn Model],
}

impl Models<'_> {
    fn register_count(&self) -> Result<usize, Error> {
        let mut count = 4usize;
        for model in self.models.iter() {
            count = count
                .checked_add(model.register_count()?)
                .ok_or(Error::LengthOverflow)?;
        }

        if usize::from(SUNSPEC_INIT_ADDR) + count > usize::from(u16::MAX) + 1 {
            return Err(Error::LengthOverflow);
        }
        Ok(count)
    }

    pub fn to_registers(&self, output: &mut [u16]) -> Result<usize, Error> {
        let count = self.register_count()?;
        if output.len() < count {
            return Err(Error::BufferTooSmall);
        }
        self.read_registers(SUNSPEC_INIT_ADDR, &mut output[..count])?;
        Ok(count)
    }

    pub fn read_registers(&self, address: u16, output: &mut [u16]) -> Result<(), Error> {
        let count = self.register_count()?;
        let start = usize::from(
            address
                .checked_sub(SUNSPEC_INIT_ADDR)
                .ok_or(Error::InvalidAddress)?,
        );
        let end = start
            .checked_add(output.len())
            .ok_or(Error::LengthOverflow)?;
        if output.is_empty() || end > count {
            return Err(Error::InvalidAddress);
        }
        for (i, word) in SIGNATURE.iter().enumerate() {
            if (start..end).contains(&i) {
                output[i - start] = *word;
            }
        }
        let mut position = SIGNATURE.len();
        for model in self.models.iter() {
            let model_end = position + model.register_count()?;
            let from = position.max(start);
            let to = model_end.min(end);
            if from < to {
                model.read_registers(from - position, &mut output[from - start..to - start])?;
            }
            position = model_end;
        }
        for (i, word) in [0xffff, 0].iter().enumerate() {
            let index = position + i;
            if (start..end).contains(&index) {
                output[index - start] = *word;
            }
        }
        Ok(())
    }

    pub fn write_registers(&mut self, address: u16, registers: &[u16]) -> Result<(), Error> {
        self.register_count()?;
        let offset = usize::from(
            address
                .checked_sub(SUNSPEC_INIT_ADDR)
                .ok_or(Error::InvalidAddress)?,
        );
        let mut position = SIGNATURE.len();
        for model in self.models.iter_mut() {
            let end = position + model.register_count()?;
            if (position..end).contains(&offset) {
                return model.write_registers(offset - position, registers);
            }
            position = end;
        }
        Err(Error::InvalidAddress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_reads_and_writes_across_models() {
        let mut common = Model1::default();
        assert!(!common.is_update());
        common.set_update(true);
        assert!(common.is_update());
        common.mn.push_str("Sun").unwrap();
        let mut controls = Model704::default();
        let mut entries: [&mut dyn Model; 2] = [&mut common, &mut controls];
        let mut models = Models {
            models: &mut entries,
        };
        let mut registers = [0; 139];
        assert_eq!(models.to_registers(&mut registers), Ok(139));
        assert_eq!(&registers[..6], &[0x5375, 0x6e53, 1, 66, 0x5375, 0x6e00]);
        assert_eq!(&registers[137..], &[0xffff, 0]);
        let mut partial = [0; 4];
        models.read_registers(40069, &mut partial).unwrap();
        assert_eq!(partial, registers[69..73]);
        models.write_registers(40094, &[0, 123]).unwrap();
        assert_eq!(
            models.write_registers(40094, &[1]),
            Err(Error::PartialPoint)
        );
        assert_eq!(
            models.write_registers(40000, &[1]),
            Err(Error::InvalidAddress)
        );
        assert_eq!(
            models.to_registers(&mut [0; 138]),
            Err(Error::BufferTooSmall)
        );
        assert_eq!(controls.wset, 123);
    }

    #[test]
    fn bounded_blocks_and_partial_reads() {
        let mut model = Model160::<2>::default();
        model
            .blocks
            .push(Model160Block {
                dca: 123,
                ..Default::default()
            })
            .unwrap();
        model
            .blocks
            .push(Model160Block {
                dca: 456,
                ..Default::default()
            })
            .unwrap();
        assert!(model.blocks.push(Model160Block::default()).is_err());
        let mut words = [0; 50];
        assert_eq!(model.to_registers(&mut words), Ok(50));
        assert_eq!(&words[..2], &[160, 48]);
        assert_eq!(words[8], 2);
        assert_eq!(words[19], 123);
        assert_eq!(words[39], 456);
        let mut partial = [0; 2];
        model.read_registers(7, &mut partial).unwrap();
        assert_eq!(partial, words[7..9]);
        assert_eq!(
            model.read_registers(49, &mut partial),
            Err(Error::InvalidAddress)
        );
    }

    #[test]
    fn writes_validate_all_points_before_mutating() {
        let mut model = Model704::default();
        model.write_registers(24, &[0, 123]).unwrap();
        let before = model.pfwinjrvrttms;
        assert_eq!(
            model.write_registers(4, &[0, 1, 0, 1]),
            Err(Error::ReadOnlyPoint("PFWInjRvrtRem"))
        );
        assert_eq!(model.pfwinjrvrttms, before);
        assert_eq!(model.wset, 123);
    }

    #[test]
    fn strings_are_bounded_and_invalid_writes_are_atomic() {
        let mut model = Model63001::<0>::default();
        let mut words = [0; 16];
        words[0] = 0x4f4b;
        model.write_registers(100, &words).unwrap();
        assert_eq!(model.string.as_str(), "OK");
        words[0] = 0xff00;
        assert_eq!(
            model.write_registers(100, &words),
            Err(Error::InvalidString("string"))
        );
        assert_eq!(model.string.as_str(), "OK");
        assert!(
            model
                .string
                .push_str("1234567890123456789012345678901")
                .is_err()
        );
    }
}
