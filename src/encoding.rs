// Byte codecs behind the simulated EncodingService. Output is capped so a
// corrupt or hostile frame cannot exhaust a worker before its heap limit.
use base64::{Engine, engine::general_purpose::STANDARD};
use mlua::{Buffer, Error, Lua, Result, Table};
use ruzstd::decoding::StreamingDecoder;
use std::io::Read;

const MAX_OUTPUT: u64 = 64 << 20;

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
            let packed = input.to_vec();
            let decoder = StreamingDecoder::new(packed.as_slice())
                .map_err(|e| Error::runtime(format!("Invalid Zstd frame: {e}")))?;
            let mut out = Vec::new();
            decoder
                .take(MAX_OUTPUT + 1)
                .read_to_end(&mut out)
                .map_err(|e| Error::runtime(format!("Invalid Zstd data: {e}")))?;
            if out.len() as u64 > MAX_OUTPUT {
                return Err(Error::runtime("Decompressed buffer exceeds 64 MiB"));
            }
            lua.create_buffer(out)
        })?,
    )
}
