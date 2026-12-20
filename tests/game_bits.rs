use wowchat::game::bits::{BitReader, BitWriter};

#[test]
fn writer_msb_first() {
    let mut w = BitWriter::default();
    w.bits(0b101, 3);
    w.flush();
    assert_eq!(w.finish().as_ref(), [0xA0]);
}

#[test]
fn bytes_go_out_before_pending_bits() {
    let mut w = BitWriter::default();
    w.bit(true);
    w.u8(0x55);
    w.bits(0x7F, 7);
    w.u8(0x66);
    assert_eq!(
        w.finish().as_ref(),
        [0x55, 0xFF, 0x66],
        "a full bit byte is written as soon as it fills"
    );
}

#[test]
fn flush_on_a_byte_boundary_writes_nothing() {
    let mut w = BitWriter::default();
    w.flush();
    w.bits(0xAB, 8);
    w.flush();
    assert_eq!(w.finish().as_ref(), [0xAB]);
}

#[test]
fn xor_skips_zero_bytes() {
    let guid = 0x0000_0012_0000_3400_u64.to_le_bytes();
    let mut w = BitWriter::default();
    w.bit_seq(&guid, &[0, 1, 2, 3, 4, 5, 6, 7]);
    w.flush();
    w.xor_byte_seq(&guid, &[1, 4, 0]);
    assert_eq!(w.finish().as_ref(), [0b0100_1000, 0x35, 0x13]);
}

#[test]
fn bits_round_trip() {
    let mut w = BitWriter::default();
    w.bits(0x1_2345, 17);
    w.bit(false);
    w.bits(0x3F, 6);
    w.flush();
    w.u32_le(0xDEAD_BEEF);
    w.bytes(b"hi");
    let data = w.finish();
    let mut r = BitReader::new(&data);
    assert_eq!(r.bits(17), Some(0x1_2345));
    assert_eq!(r.bit(), Some(false));
    assert_eq!(r.bits(6), Some(0x3F));
    r.reset();
    assert_eq!(r.u32_le(), Some(0xDEAD_BEEF));
    assert_eq!(r.string(2).as_deref(), Some("hi"));
}

#[test]
fn guid_round_trip() {
    let guid = 0x0700_0000_00AB_00CD_u64;
    let order = [3, 0, 7, 1, 6, 2, 5, 4];
    let mut w = BitWriter::default();
    w.bit_seq(&guid.to_le_bytes(), &order);
    w.flush();
    w.xor_byte_seq(&guid.to_le_bytes(), &order);
    let data = w.finish();
    let mut r = BitReader::new(&data);
    let mut mask = [0u8; 8];
    r.bit_seq(&mut mask, &order);
    r.reset();
    assert_eq!(r.xor_byte_seq(&mut mask, &order), Some(()));
    assert_eq!(u64::from_le_bytes(mask), guid);
}

#[test]
fn reader_past_end_is_none() {
    let mut r = BitReader::new(&[0xFF]);
    assert_eq!(r.bits(8), Some(0xFF));
    assert_eq!(r.bit(), None);
    assert_eq!(r.u8(), None);
    let mut mask = [1u8; 8];
    assert_eq!(BitReader::new(&[]).xor_byte_seq(&mut mask, &[0]), None);
}
