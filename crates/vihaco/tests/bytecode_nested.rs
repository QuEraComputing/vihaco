// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

use vihaco::{
    Execute, HasInstructionSet, SSTFile,
    bytecode::{self, Directory, Encoded, Extra, Payload, assemble},
    component, composite, dialect,
    eyre::{Result, ensure},
    module::{LocalModule, ProgramDirective, TypeDef},
    syntax::{HeaderDeclarations, ParsedModule, lower_code},
};

// Deliberately declare modules in the opposite order to the component list.
#[dialect]
#[vihaco(crate = ::vihaco)]
pub mod gate {
    #[instruction]
    pub struct Open;
}

#[dialect]
#[vihaco(crate = ::vihaco)]
pub mod tone {
    #[instruction]
    pub struct Play(pub u32);
    #[instruction]
    pub struct Stop;
}

impl Payload for tone::Play {
    fn encode(&self, _: &[TypeDef], out: &mut Vec<u8>) -> Result<()> {
        out.extend(self.0.to_le_bytes());
        Ok(())
    }
    fn decode(bytes: &[u8], _: &[TypeDef]) -> Result<Self> {
        Ok(Self(u32::from_le_bytes(bytes.try_into()?)))
    }
}

#[component]
#[vihaco(crate = ::vihaco)]
#[instructions { tone, gate }]
pub struct Port;

impl<I> Execute<I> for Port {
    type Message = ();
    type Effect = ();
    type Error = std::convert::Infallible;
    fn execute(&mut self, _: &I, _: ()) -> Result<(), Self::Error> {
        Ok(())
    }
}

#[composite]
#[vihaco(crate = ::vihaco)]
pub struct Rack {
    #[device(8, alias = "rf")]
    channel: Port,
}

#[composite]
#[vihaco(crate = ::vihaco)]
pub struct Bench {
    #[device(19)]
    tx: Rack,
    #[device(240)]
    rx: Rack,
}

#[test]
fn nested_slots_are_local_to_the_provider() {
    use vihaco::__private::{HasInventory, LeafAt};

    fn check<M: HasInventory, const SLOT: usize, I>(codes: &[u8])
    where
        M::Provider: LeafAt<SLOT, Instruction = I>,
    {
        assert_eq!(<M::Provider as LeafAt<SLOT>>::DEVICE_CODES, codes);
    }

    check::<Rack, 0, tone::Play>(&[8]);
    check::<Rack, 1, tone::Stop>(&[8]);
    check::<Rack, 2, gate::Open>(&[8]);
    check::<Bench, 0, tone::Play>(&[19, 8]);
    check::<Bench, 1, tone::Stop>(&[19, 8]);
    check::<Bench, 2, gate::Open>(&[19, 8]);
    check::<Bench, 3, tone::Play>(&[240, 8]);
    check::<Bench, 4, tone::Stop>(&[240, 8]);
    check::<Bench, 5, gate::Open>(&[240, 8]);
}

#[derive(Debug, Default, PartialEq)]
pub struct Rate(u32);

impl Extra for Rate {
    fn encode(&self, out: &mut Vec<u8>) -> Result<()> {
        out.extend(self.0.to_le_bytes());
        Ok(())
    }
    fn decode(bytes: &[u8]) -> Result<Self> {
        Ok(Self(u32::from_le_bytes(bytes.try_into()?)))
    }
}

#[test]
fn nested_inventory() -> Result<()> {
    let file = SSTFile::from_text(
        "sst v3\n.section wave\n.text\ntx::rf::gate::open\nrx::channel::gate::open\nrx::rf::tone::stop\ntx::rf::tone::play 17\n",
    )?;
    let p = ParsedModule::<
        <Bench as HasInstructionSet>::Syntax,
        HeaderDeclarations<ProgramDirective>,
    >::parse_section(file.section("wave").unwrap())?;
    let m = LocalModule {
        code: lower_code(p.code, &p.symbols, &mut ())?,
        extra: Rate(48000),
        ..Default::default()
    };
    let b = bytecode::encode_with_extra::<Bench, Rate>("wave", &m)?;
    assert_eq!(
        b,
        assemble(vec![Encoded::new_with_extra::<Bench>("wave", &m)?])?
    );
    assert_eq!(bytecode::decode_with_extra::<Bench, Rate>(&b, "wave")?, m);
    assert!(bytecode::decode::<Bench>(&b, "wave").is_err());
    let dir = Directory::open(&b)?;
    let s = dir.select("wave")?;
    assert_eq!(s.record(0)?, [19, 8, 1, 0]);
    assert_eq!(s.record(1)?, [240, 8, 1, 0]);
    assert_eq!(s.record(2)?, [240, 8, 0, 1]);
    assert_eq!(s.record(3)?, [19, 8, 0, 0, 17, 0, 0, 0]);
    assert_eq!(s.load_with_extra::<Bench, Rate>()?, m);
    assert!(s.load::<Bench>().is_err());
    for i in 0..4 {
        let mut bad = b.clone();
        let n = bad.len();
        bad[n - 20 + i] = 255;
        ensure!(
            Directory::open(&bad)?
                .select("wave")?
                .load_with_extra::<Bench, Rate>()
                .is_err(),
            "bad key accepted"
        );
    }
    Ok(())
}
