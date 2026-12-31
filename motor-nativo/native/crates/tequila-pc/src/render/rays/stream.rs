use super::*;
use crate::render::shelf::{Room, Shelf};

// b0 (24 DWORDs), t0 and t1 (two 64-bit addresses), Dispatch(x,1,1).
// u0 is the same pool throughout the batch. Positions never accesses u1.
pub(crate) const WORDS_PER_RUN: usize = 31;
pub(crate) struct PositionStream {
    signature: ID3D12CommandSignature,
    buffer: Mapped,
    slots: Shelf,
    pub(crate) batches: AtomicU64,
    pub(crate) runs: AtomicU64,
    pub(crate) full: AtomicU64,
}

impl PositionStream {
    pub(crate) fn new(device: &ID3D12Device, root: &ID3D12RootSignature) -> Result<Self, String> {
        let mut args = [D3D12_INDIRECT_ARGUMENT_DESC::default(); 4];
        args[0].Type = D3D12_INDIRECT_ARGUMENT_TYPE_CONSTANT;
        args[0].Anonymous.Constant = D3D12_INDIRECT_ARGUMENT_DESC_0_1 {
            RootParameterIndex: 0, DestOffsetIn32BitValues: 0, Num32BitValuesToSet: 24,
        };
        for index in [1, 2] {
            args[index].Type = D3D12_INDIRECT_ARGUMENT_TYPE_SHADER_RESOURCE_VIEW;
            args[index].Anonymous.ShaderResourceView = D3D12_INDIRECT_ARGUMENT_DESC_0_3 { RootParameterIndex: index as u32 };
        }
        args[3].Type = D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH;
        let desc = D3D12_COMMAND_SIGNATURE_DESC {
            ByteStride: (4 * WORDS_PER_RUN) as u32, NumArgumentDescs: 4, pArgumentDescs: args.as_ptr(), NodeMask: 0,
        };
        let mut signature = None;
        // SAFETY: args lives through creation. The first three slots match rays.hlsl.
        unsafe { device.CreateCommandSignature(&desc, root, &mut signature) }.map_err(|e| e.to_string())?;
        let signature = signature.ok_or("missing RT command signature")?;
        Ok(Self {
            signature,
            buffer: Mapped::new(device, crate::render::shelf::SHELF)?,
            slots: Shelf::default(),
            batches: AtomicU64::new(0), runs: AtomicU64::new(0), full: AtomicU64::new(0),
        })
    }

    /// The caller must attach the returned room to the list until retirement.
    /// The list has the matching root signature, with disjoint output regions.
    pub(crate) unsafe fn issue(
        &self, list: &ID3D12GraphicsCommandList7, pso: &ID3D12PipelineState, pool: u64,
        commands: impl ExactSizeIterator<Item = [u32; WORDS_PER_RUN]>,
    ) -> Option<Room> {
        let count = u32::try_from(commands.len()).ok()?;
        let Some((room, at)) = self.slots.reserve(u64::from(count) * (4 * WORDS_PER_RUN as u64)) else {
            self.full.fetch_add(1, Relaxed);
            return None;
        };
        let dest = (self.buffer.cpu + at as usize) as *mut [u32; WORDS_PER_RUN];
        let mut written = 0;
        for command in commands.take(count as usize) {
            // SAFETY: one private contiguous reservation, aligned to 512 bytes.
            unsafe { dest.add(written).write(command) };
            written += 1;
        }
        if written != count as usize || written == 0 { return None }
        // SAFETY: caller's list, matching layout and live SRVs. Only b0/t0/t1
        // are reset by ExecuteIndirect. The next phase rebinds from scratch.
        unsafe {
            list.SetPipelineState(pso);
            list.SetComputeRootUnorderedAccessView(3, pool);
            list.ExecuteIndirect(&self.signature, count, &self.buffer.resource, at, None, 0);
        }
        self.runs.fetch_add(u64::from(count), Relaxed);
        self.batches.fetch_add(1, Relaxed);
        Some(room)
    }
}
