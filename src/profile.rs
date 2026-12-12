pub const BUILD: u32 = 1794606036;
pub const IMAGE_SIZE: usize = 0xB06D000;
pub const TARGETS: [usize; 2] = [0x4DDA0F0, 0x4DDA160];
pub const DISPATCH: [(usize, usize); 4] = [
    (0x61B0E98, 0x4DDA1A0),
    (0x61A7178, 0x4DDA220),
    (0x61B0EE8, 0x1F6AF30),
    (0x61A7218, 0x4DDA220),
];
pub const SIGNATURES: [(usize, [u8; 32]); 2] = [
    (
        0x4DDA0F0,
        [
            65, 87, 65, 86, 65, 85, 65, 84, 86, 87, 83, 72, 131, 236, 32, 139, 121, 8, 68, 15, 183,
            113, 24, 72, 137, 206, 77, 133, 246, 116, 43, 76,
        ],
    ),
    (
        0x4DDA160,
        [
            72, 139, 1, 76, 141, 5, 54, 0, 0, 0, 72, 139, 64, 56, 76, 57, 192, 15, 132, 41, 0, 0,
            0, 76, 141, 5, 18, 1, 0, 0, 76, 57,
        ],
    ),
];
pub const REGIONS: [(usize, usize, u64); 7] = [
    (0x4DDA0F0, 111, 0xF1C8A7C7A30412B8),
    (0x4DDA160, 58, 0x25FF23A6512AB120),
    (0x4DDA1A0, 90, 0x1E4F699964410FC1),
    (0x4F4E2C0, 151, 0xB8C77E4953FF00B0),
    (0x16FA0, 9, 0x4C8A44BFF001C953),
    (0xBD6A0, 14, 0xF545B8984B9415DC),
    (0x1F6AF30, 118, 0xD072A7CFCB87647C),
];
