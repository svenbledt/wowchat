mod common;

use common::{field, fixture, hex, unhex};
use num_bigint::BigUint;
use wowchat::crypto::header::{BasicCrypt, HeaderCrypt, MopCrypt, TbcCrypt, WotlkCrypt};
use wowchat::crypto::{hwid, rc4::Rc4, sha1_randx::Sha1Randx, srp::SrpClient};

#[test]
fn rc4_matches_scala() {
    for v in fixture("rc4").as_array().unwrap() {
        let mut data = field(v, "in");
        Rc4::new(&field(v, "key")).apply(&mut data);
        assert_eq!(hex(&data), v["out"].as_str().unwrap());
    }
}

#[test]
fn srp_matches_scala() {
    for v in fixture("srp").as_array().unwrap() {
        let mut client = SrpClient::new_with_a(BigUint::from_bytes_be(&field(v, "a")));
        let proof = client.step1(
            v["account"].as_str().unwrap().as_bytes(),
            v["password"].as_str().unwrap(),
            &field(v, "B"),
            &field(v, "g"),
            &field(v, "N"),
            &field(v, "s"),
        );
        assert_eq!(
            hex(&proof.a_pub),
            v["A"].as_str().unwrap(),
            "A for {}",
            v["account"]
        );
        assert_eq!(
            hex(&proof.m1),
            v["M1"].as_str().unwrap(),
            "M1 for {}",
            v["account"]
        );
        assert_eq!(
            hex(&client.session_key()),
            v["K"].as_str().unwrap(),
            "K for {}",
            v["account"]
        );
        assert_eq!(
            hex(&client.expected_m2()),
            v["M2_expected"].as_str().unwrap(),
            "M2 for {}",
            v["account"]
        );
    }
}

fn check_crypt(kind: &str, make: fn() -> Box<dyn HeaderCrypt>) {
    let vectors = fixture("header_crypt");
    let Some(list_of) = vectors[kind].as_array() else {
        panic!("no {kind} vectors")
    };
    for v in list_of {
        let mut crypt = make();
        assert!(!crypt.is_init());
        crypt.init(&field(v, "session_key"));
        assert!(crypt.is_init());
        let list = |k: &str| {
            v[k].as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .map(|x| unhex(x.as_str().unwrap_or_default()))
                .collect::<Vec<_>>()
        };
        let (ei, eo, di, dout) = (
            list("encrypt_in"),
            list("encrypt_out"),
            list("decrypt_in"),
            list("decrypt_out"),
        );
        for n in 0..3 {
            let mut e = ei[n].clone();
            crypt.encrypt(&mut e);
            assert_eq!(e, eo[n], "{kind} encrypt #{n}");
            let mut d = di[n].clone();
            crypt.decrypt(&mut d);
            assert_eq!(d, dout[n], "{kind} decrypt #{n}");
        }
    }
}

#[test]
fn basic_header_crypt_matches_scala() {
    check_crypt("basic", || Box::new(BasicCrypt::default()));
}

#[test]
fn tbc_header_crypt_matches_scala() {
    check_crypt("tbc", || Box::new(TbcCrypt::default()));
}

#[test]
fn wotlk_header_crypt_matches_scala() {
    check_crypt("wotlk", || Box::new(WotlkCrypt::default()));
}

#[test]
fn mop_header_crypt_matches_scala() {
    check_crypt("mop", || Box::new(MopCrypt::default()));
}

#[test]
fn uninitialised_crypt_passes_data_through() {
    let mut crypt = WotlkCrypt::default();
    let mut data = [1u8, 2, 3, 4];
    crypt.encrypt(&mut data);
    assert_eq!(data, [1, 2, 3, 4]);
}

#[test]
fn hwid_matches_scala() {
    for v in fixture("hwid").as_array().unwrap() {
        let identity = v["identity"].as_str().unwrap();
        assert_eq!(hwid::uuid_of(identity), v["uuid"].as_str().unwrap());
        assert_eq!(
            hex(&hwid::for_identity(identity)),
            v["trailer"].as_str().unwrap(),
            "{identity}"
        );
    }
}

#[test]
fn hwid_components_round_trip() {
    let trailer = hwid::for_identity("TESTBOT");
    let parts = hwid::components(&trailer);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].0, 1);
    assert_eq!(&trailer[4..36], &parts[0].1);
    assert_eq!(hwid::components(&[1, 0]), Vec::new());
}

#[test]
fn sha1_randx_matches_scala() {
    for v in fixture("sha1randx").as_array().unwrap() {
        let mut randx = Sha1Randx::new(&field(v, "seed"));
        for out in v["outputs"].as_array().unwrap() {
            assert_eq!(hex(&randx.generate(16)), out.as_str().unwrap());
        }
    }
}
