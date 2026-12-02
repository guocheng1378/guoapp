use go_compat::gocrypto;

#[test]
fn fips197_c1_roundtrip() {
    let key: [u8; 16] = (0..=15u8).collect::<Vec<_>>().try_into().unwrap();
    let pt: [u8; 16] = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ];
    let mut rk = [[0u8; 16]; 11];
    for (i, k) in gocrypto::aes_expand_key(&key).iter().take(11).enumerate() {
        rk[i] = *k;
    }
    let mut block = pt;
    gocrypto::aes128_encrypt_block(&rk, &mut block);
    assert_eq!(
        block,
        [
            0x69, 0xc4, 0xe0, 0xd8, 0x6a, 0x7b, 0x04, 0x30, 0xd8, 0xcd, 0xb7, 0x80, 0x70, 0xb4,
            0xc5, 0x5a
        ]
    );
    let mut b2 = block;
    gocrypto::aes128_decrypt_block(&rk, &mut b2);
    assert_eq!(b2, pt);
}

#[test]
fn cbc_roundtrip() {
    let key = [
        0xf6u8, 0x32, 0x2f, 0xa1, 0xc0, 0x64, 0x37, 0x0e, 0xa4, 0x0c, 0x8c, 0xdc, 0x20, 0x64, 0x9f,
        0x8e,
    ];
    let iv = [0x42u8; 16];
    let mut data: Vec<u8> = (0..64u8).collect();
    let orig = data.clone();
    gocrypto::aes128_cbc_encrypt(&key, &iv, &mut data);
    gocrypto::aes128_cbc_decrypt(&key, &iv, &mut data);
    assert_eq!(data, orig);
}
