//! Strongly typed SunSpec models and their Modbus register representation.
use std::{error::Error as StdError, fmt};

pub const SUNSPEC_INIT_ADDR: u16 = 40000;
const SIGNATURE: [u16; 2] = [0x5375, 0x6e53];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    LengthOverflow,
    InvalidAddress,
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
            Self::PartialPoint => write!(f, "write must contain complete points"),
            Self::ReadOnlyPoint(name) => write!(f, "point {name} is read-only"),
            Self::InvalidString(name) => write!(f, "invalid or oversized string for point {name}"),
            Self::InvalidLayout(name) => write!(f, "invalid register layout for point {name}"),
        }
    }
}

impl StdError for Error {}

#[derive(Debug, Clone, Copy)]
pub struct PointInfo {
    pub name: &'static str,
    /// Offset from the start of the model, including its two-register header.
    pub offset: usize,
    pub length: usize,
    pub writable: bool,
    /// `None` when the source definition does not specify mandatory status.
    pub mandatory: Option<bool>,
    /// Original SunSpec type, if known from the XML definition.
    pub sunspec_type: Option<&'static str>,
}

trait RegisterValue {
    fn encode(&self, info: PointInfo) -> Result<Vec<u16>, Error>;
    fn decode(&mut self, info: PointInfo, registers: &[u16]) -> Result<(), Error>;
}

macro_rules! number {
    ($($t:ty),*) => {$(
        impl RegisterValue for $t {
            fn encode(&self, info: PointInfo) -> Result<Vec<u16>, Error> {
                let bytes = self.to_be_bytes();
                if bytes.len() != info.length * 2 {
                    return Err(Error::InvalidLayout(info.name));
                }
                Ok(bytes.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]])).collect())
            }
            fn decode(&mut self, info: PointInfo, registers: &[u16]) -> Result<(), Error> {
                let bytes: Vec<u8> = registers.iter().flat_map(|r| r.to_be_bytes()).collect();
                let bytes = bytes.try_into().map_err(|_| Error::InvalidLayout(info.name))?;
                *self = <$t>::from_be_bytes(bytes);
                Ok(())
            }
        }
    )*};
}
number!(u16, u32, u64, u128, i16, i32, i64, f32);

impl RegisterValue for [u8; 6] {
    fn encode(&self, info: PointInfo) -> Result<Vec<u16>, Error> {
        if info.length != 3 {
            return Err(Error::InvalidLayout(info.name));
        }
        Ok(self
            .chunks_exact(2)
            .map(|p| u16::from_be_bytes([p[0], p[1]]))
            .collect())
    }

    fn decode(&mut self, info: PointInfo, registers: &[u16]) -> Result<(), Error> {
        let bytes: Vec<u8> = registers.iter().flat_map(|r| r.to_be_bytes()).collect();
        *self = bytes
            .try_into()
            .map_err(|_| Error::InvalidLayout(info.name))?;
        Ok(())
    }
}

impl RegisterValue for String {
    fn encode(&self, info: PointInfo) -> Result<Vec<u16>, Error> {
        if self.len() > info.length * 2 || self.as_bytes().contains(&0) {
            return Err(Error::InvalidString(info.name));
        }
        let mut bytes = self.as_bytes().to_vec();
        bytes.resize(info.length * 2, 0);
        Ok(bytes
            .chunks_exact(2)
            .map(|p| u16::from_be_bytes([p[0], p[1]]))
            .collect())
    }
    fn decode(&mut self, info: PointInfo, registers: &[u16]) -> Result<(), Error> {
        let mut bytes: Vec<u8> = registers.iter().flat_map(|r| r.to_be_bytes()).collect();
        while bytes.last() == Some(&0) {
            bytes.pop();
        }
        if bytes.contains(&0) {
            return Err(Error::InvalidString(info.name));
        }
        *self = String::from_utf8(bytes).map_err(|_| Error::InvalidString(info.name))?;
        Ok(())
    }
}

trait ModelData {
    fn number(&self) -> u16;
    fn length(&self) -> Result<u16, Error>;
    fn visit(&self, f: &mut dyn FnMut(PointInfo, &dyn RegisterValue));
    fn visit_mut(&mut self, f: &mut dyn FnMut(PointInfo, &mut dyn RegisterValue));
}

include!(concat!(env!("OUT_DIR"), "/typed_models.rs"));

impl Model {
    pub fn number(&self) -> u16 {
        self.data().number()
    }

    pub fn point_info(&self) -> Result<Vec<PointInfo>, Error> {
        self.data().length()?;
        let mut points = Vec::new();
        self.data().visit(&mut |info, _| points.push(info));
        points.sort_by_key(|point| point.offset);
        Ok(points)
    }

    pub fn to_registers(&self) -> Result<Vec<u16>, Error> {
        let data = self.data();
        let length = usize::from(data.length()?);
        let mut registers = vec![0; length + 2];
        let mut occupied = vec![false; length + 2];
        registers[0] = data.number();
        registers[1] = length as u16;
        occupied[0] = true;
        occupied[1] = true;
        let mut result = Ok(());
        data.visit(&mut |info, value| {
            if result.is_err() {
                return;
            }
            result = (|| {
                let end = info
                    .offset
                    .checked_add(info.length)
                    .ok_or(Error::LengthOverflow)?;
                if end > registers.len() || occupied[info.offset..end].iter().any(|v| *v) {
                    return Err(Error::InvalidLayout(info.name));
                }
                let encoded = value.encode(info)?;
                registers[info.offset..end].copy_from_slice(&encoded);
                occupied[info.offset..end].fill(true);
                Ok(())
            })();
        });
        result?;
        Ok(registers)
    }

    /// Writes complete, writable points atomically. `offset` includes the model header.
    pub fn write_registers(&mut self, offset: usize, registers: &[u16]) -> Result<(), Error> {
        if registers.is_empty() {
            return Err(Error::InvalidAddress);
        }
        self.data().length()?;
        let end = offset
            .checked_add(registers.len())
            .ok_or(Error::LengthOverflow)?;
        let mut updated = self.clone();
        let mut covered = vec![false; registers.len()];
        let mut result = Ok(());
        updated.data_mut().visit_mut(&mut |info, value| {
            if result.is_err() {
                return;
            }
            let point_end = info.offset + info.length;
            if info.offset >= end || point_end <= offset {
                return;
            }
            result = (|| {
                if info.offset < offset || point_end > end {
                    return Err(Error::PartialPoint);
                }
                if !info.writable {
                    return Err(Error::ReadOnlyPoint(info.name));
                }
                let range = info.offset - offset..point_end - offset;
                value.decode(info, &registers[range.clone()])?;
                covered[range].fill(true);
                Ok(())
            })();
        });
        result?;
        if covered.iter().any(|covered| !covered) {
            return Err(Error::InvalidAddress);
        }
        *self = updated;
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Models {
    pub models: Vec<Model>,
}

impl Models {
    pub fn new() -> Self {
        Self::default()
    }

    /// Encodes the signature, all models in order, and the end marker.
    pub fn to_registers(&self) -> Result<Vec<u16>, Error> {
        let mut registers = SIGNATURE.to_vec();
        for model in &self.models {
            registers.extend(model.to_registers()?);
        }
        registers.extend([0xffff, 0]);
        if usize::from(SUNSPEC_INIT_ADDR) + registers.len() > usize::from(u16::MAX) + 1 {
            return Err(Error::LengthOverflow);
        }
        Ok(registers)
    }

    pub fn read_registers(&self, address: u16, count: u16) -> Result<Vec<u16>, Error> {
        let registers = self.to_registers()?;
        let start = address
            .checked_sub(SUNSPEC_INIT_ADDR)
            .ok_or(Error::InvalidAddress)? as usize;
        let end = start
            .checked_add(count as usize)
            .ok_or(Error::LengthOverflow)?;
        if count == 0 {
            return Err(Error::InvalidAddress);
        }
        Ok(registers
            .get(start..end)
            .ok_or(Error::InvalidAddress)?
            .to_vec())
    }

    pub fn write_registers(&mut self, address: u16, registers: &[u16]) -> Result<(), Error> {
        self.to_registers()?;
        let address = address
            .checked_sub(SUNSPEC_INIT_ADDR)
            .ok_or(Error::InvalidAddress)? as usize;
        let mut start = SIGNATURE.len();
        for model in &mut self.models {
            let end = start
                .checked_add(usize::from(model.data().length()?) + 2)
                .ok_or(Error::LengthOverflow)?;
            if (start..end).contains(&address) {
                return model.write_registers(address - start, registers);
            }
            start = end;
        }
        Err(Error::InvalidAddress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_values_and_reads_across_models() {
        let meter = Model213 {
            a: 12.5,
            hz: 60.05,
            ..Default::default()
        };
        let common = Model1 {
            mn: "Sun".into(),
            ..Default::default()
        };
        let models = Models {
            models: vec![common.into(), meter.into()],
        };
        let registers = models.to_registers().unwrap();
        assert_eq!(&registers[..6], &[0x5375, 0x6e53, 1, 66, 0x5375, 0x6e00]);
        assert_eq!(&registers[70..74], &[213, 124, 0x4148, 0]);
        assert_eq!(models.read_registers(40069, 4).unwrap(), registers[69..73]);
        assert_eq!(&registers[registers.len() - 2..], &[0xffff, 0]);
    }

    #[test]
    fn update_flag_is_manual_and_not_encoded() {
        let mut model = Model::from(Model1::default());
        let registers = model.to_registers().unwrap();

        assert!(!model.is_update());
        model.set_update(true);
        assert!(model.is_update());
        assert_eq!(model.to_registers().unwrap(), registers);

        if let Model::Model1(model) = model {
            assert!(model.update);
        } else {
            panic!("wrong model")
        }
    }

    #[test]
    fn repeated_blocks_are_independent_and_set_count() {
        let mut model = Model160::default();
        model.blocks.push(Model160Block {
            dca: 123,
            ..Default::default()
        });
        model.blocks.push(Model160Block {
            dca: 456,
            ..Default::default()
        });
        let regs = Model::from(model).to_registers().unwrap();
        assert_eq!(&regs[..2], &[160, 48]);
        assert_eq!(regs[8], 2);
        assert_eq!(regs[19], 123);
        assert_eq!(regs[39], 456);

        let mut combiner = Model403::default();
        combiner.blocks.push(Model403Block {
            indca: -3,
            ..Default::default()
        });
        let regs = Model::from(combiner).to_registers().unwrap();
        assert_eq!(&regs[..2], &[403, 24]);
        assert_eq!(regs[6], 1);
        assert_eq!(regs[23], (-3i16) as u16);
    }

    #[test]
    fn repeated_curve_points_are_writable_and_independent() {
        let mut curve = Model126::default();
        curve.blocks.push(Model126Block::default());
        curve.blocks.push(Model126Block::default());
        let mut model = Model::from(curve);
        model.write_registers(68, &[995]).unwrap();
        let Model::Model126(curve) = model else {
            panic!("wrong model")
        };
        assert_eq!(curve.blocks[1].v1, 995);
        assert_eq!(curve.blocks[0].v1, u16::MAX);
    }

    #[test]
    fn writes_check_access_and_are_atomic() {
        let mut model = Model::from(Model704::default());
        model.write_registers(24, &[0, 123]).unwrap();
        let before = model.to_registers().unwrap();
        assert_eq!(model.write_registers(24, &[1]), Err(Error::PartialPoint));
        assert_eq!(
            model.write_registers(4, &[0, 1, 0, 1]),
            Err(Error::ReadOnlyPoint("PFWInjRvrtRem"))
        );
        assert_eq!(model.to_registers().unwrap(), before);
        let Model::Model704(model) = model else {
            panic!("wrong model")
        };
        assert_eq!(model.wset, 123);
    }

    #[test]
    fn metadata_and_string_validation() {
        let model = Model::from(Model1::default());
        let points = model.point_info().unwrap();
        let manufacturer = points.iter().find(|p| p.name == "Mn").unwrap();
        assert_eq!(manufacturer.mandatory, Some(true));
        assert_eq!(manufacturer.sunspec_type, Some("string"));
        assert!(!manufacturer.writable);
        let address = points.iter().find(|p| p.name == "DA").unwrap();
        assert_eq!(address.mandatory, Some(false));
        assert!(address.writable);
        let bad = Model1 {
            mn: "a".repeat(33),
            ..Default::default()
        };
        assert_eq!(
            Model::from(bad).to_registers(),
            Err(Error::InvalidString("Mn"))
        );
    }

    #[test]
    fn writable_float_and_string_round_trip() {
        let mut model = Model::from(Model63001::default());
        let points = model.point_info().unwrap();
        let float = points.iter().find(|p| p.name == "float32").unwrap();
        let string = points.iter().find(|p| p.name == "string").unwrap();
        model.write_registers(float.offset, &[0x4148, 0]).unwrap();
        let mut words = vec![0; string.length];
        words[0] = 0x4f4b;
        model.write_registers(string.offset, &words).unwrap();
        let before = model.to_registers().unwrap();
        words[0] = 0xff00;
        assert_eq!(
            model.write_registers(string.offset, &words),
            Err(Error::InvalidString("string"))
        );
        assert_eq!(model.to_registers().unwrap(), before);
        let Model::Model63001(model) = model else {
            panic!("wrong model")
        };
        assert_eq!(model.float32, 12.5);
        assert_eq!(model.string, "OK");
    }

    #[test]
    fn collection_writes_use_absolute_addresses() {
        let mut models = Models {
            models: vec![Model1::default().into(), Model704::default().into()],
        };
        models.write_registers(40094, &[0, 123]).unwrap();
        let Model::Model704(model) = &models.models[1] else {
            panic!("wrong model")
        };
        assert_eq!(model.wset, 123);
        assert_eq!(
            models.write_registers(40000, &[1]),
            Err(Error::InvalidAddress)
        );
        assert_eq!(
            models.write_registers(40094, &[1]),
            Err(Error::PartialPoint)
        );
    }

    #[test]
    fn eui48_is_binary_not_utf8() {
        let ethernet = Model11 {
            mac: [0x00, 0x80, 0xff, 0x01, 0x02, 0x03],
            ..Default::default()
        };
        let model = Model::from(ethernet);
        assert_eq!(
            &model.to_registers().unwrap()[5..8],
            &[0x0080, 0xff01, 0x0203]
        );
        let mac = model
            .point_info()
            .unwrap()
            .into_iter()
            .find(|p| p.name == "MAC")
            .unwrap();
        assert_eq!(mac.sunspec_type, Some("eui48"));
    }
}
