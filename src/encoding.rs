// Byte codecs behind the simulated EncodingService. Output is capped so a
// corrupt or hostile frame cannot exhaust a worker before its heap limit.
use anyhow::{Context, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use mlua::{Buffer, Error, Lua, Result, Table};
use ruzstd::decoding::{
    BlockDecodingStrategy, FrameDecoder,
    errors::{FrameDecoderError, ReadFrameHeaderError},
};

const MAX_OUTPUT: usize = 64 << 20;

pub fn install(lua: &Lua, host: &Table) -> Result<()> {
    host.set(
        "base64Encode",
        lua.create_function(|lua, input: Buffer| {
            lua.create_buffer(STANDARD.encode(input.to_vec()))
        })?,
    )?;
    host.set(
        "base64Decode",
        lua.create_function(|lua, input: Buffer| {
            let bytes = STANDARD
                .decode(input.to_vec())
                .map_err(|e| Error::runtime(format!("Invalid base64: {e}")))?;
            lua.create_buffer(bytes)
        })?,
    )?;
    host.set(
        "zstdDecompress",
        lua.create_function(|lua, input: Buffer| {
            let out = unzstd(&input.to_vec())
                .map_err(|e| Error::runtime(format!("Invalid Zstd data: {e:#}")))?;
            lua.create_buffer(out)
        })?,
    )
}

fn unzstd(mut input: &[u8]) -> anyhow::Result<Vec<u8>> {
    ensure!(!input.is_empty(), "empty input");
    let mut decoder = FrameDecoder::new();
    let mut out = Vec::new();
    while !input.is_empty() {
        match decoder.init(&mut input) {
            Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame {
                length,
                ..
            })) => {
                input = input
                    .get(length as usize..)
                    .context("truncated skippable frame")?;
                continue;
            }
            result => result?,
        }
        while !decoder.is_finished() {
            decoder.decode_blocks(&mut input, BlockDecodingStrategy::UptoBytes(1 << 20))?;
            decoder.collect_to_writer(&mut out)?;
            ensure!(out.len() <= MAX_OUTPUT, "output exceeds 64 MiB");
        }
        if let Some(expected) = decoder.get_checksum_from_data() {
            ensure!(
                decoder.get_calculated_checksum() == Some(expected),
                "checksum mismatch"
            );
        }
    }
    Ok(out)
}
