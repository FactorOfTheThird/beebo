// Direct3D 11 into a DirectComposition visual: a per-pixel transparent window with no redirection surface.
// Everything is CPU-built triangles in one dynamic vertex buffer; one tiny shader. No MSAA: it cost ~50 MB for blocky art.
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::Fxc::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::*;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Vertex {
    pub p: [f32; 3],  // x right, y up (= -screen y), z toward viewer; logical px
    pub uv: [f32; 2], // atlas
    pub c: [f32; 4],  // linear rgb, alpha
}

const SHADER: &str = r#"
cbuffer C : register(b0) { float2 scr; float2 pad; };
struct V { float3 p : POSITION; float2 uv : TEXCOORD; float4 c : COLOR; };
struct P { float4 p : SV_Position; float2 uv : TEXCOORD; float4 c : COLOR; };
P vs(V v) { P o; o.p = float4(v.p.x * 2 / scr.x - 1, v.p.y * 2 / scr.y + 1, (1500 - v.p.z) / 2000, 1); o.uv = v.uv; o.c = v.c; return o; }
Texture2D T : register(t0); SamplerState S : register(s0);
float4 ps(P i) : SV_Target {
  float4 c = T.Sample(S, i.uv) * i.c;
  if (c.a < 0.05) discard;
  float3 s = c.rgb <= 0.0031308 ? c.rgb * 12.92 : 1.055 * pow(abs(c.rgb), 1 / 2.4) - 0.055;
  return float4(s * c.a, c.a);
}
"#;

pub struct Gfx {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    swap: IDXGISwapChain1,
    _dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    depth: Option<ID3D11DepthStencilView>,
    vb: Option<ID3D11Buffer>,
    vb_cap: usize,
    cb: ID3D11Buffer,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    srv: ID3D11ShaderResourceView,
    sampler: ID3D11SamplerState,
    blend: ID3D11BlendState,
    depth_on: ID3D11DepthStencilState,
    depth_off: ID3D11DepthStencilState,
    raster: ID3D11RasterizerState,
    pub w: u32,
    pub h: u32,
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<ID3DBlob> {
    let mut blob = None;
    let mut err = None;
    let r = unsafe { D3DCompile(SHADER.as_ptr() as _, SHADER.len(), None, None, None, entry, target, 0, 0, &mut blob, Some(&mut err)) };
    if let Some(e) = err {
        let msg = unsafe { std::slice::from_raw_parts(e.GetBufferPointer() as *const u8, e.GetBufferSize()) };
        if r.is_err() { panic!("shader: {}", String::from_utf8_lossy(msg)) }
    }
    r?;
    Ok(blob.unwrap())
}
fn bytes(b: &ID3DBlob) -> &[u8] { unsafe { std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()) } }

impl Gfx {
    /// atlas: RGBA8 sRGB pixels, aw x ah
    pub fn new(hwnd: HWND, w: u32, h: u32, atlas: &[u8], aw: u32, ah: u32) -> Result<Gfx> {
        unsafe {
            let mut device = None;
            let mut ctx = None;
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))?;
            let (device, ctx): (ID3D11Device, ID3D11DeviceContext) = (device.unwrap(), ctx.unwrap());
            let dxgi: IDXGIDevice = device.cast()?;
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w, Height: h, Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap = factory.CreateSwapChainForComposition(&device, &desc, None)?;
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            let visual = dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            dcomp.Commit()?;

            let vsb = compile(s!("vs"), s!("vs_5_0"))?;
            let psb = compile(s!("ps"), s!("ps_5_0"))?;
            let mut vs = None; device.CreateVertexShader(bytes(&vsb), None, Some(&mut vs))?;
            let mut ps = None; device.CreatePixelShader(bytes(&psb), None, Some(&mut ps))?;
            let el = |name: PCSTR, fmt, off| D3D11_INPUT_ELEMENT_DESC { SemanticName: name, SemanticIndex: 0, Format: fmt, InputSlot: 0,
                AlignedByteOffset: off, InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA, InstanceDataStepRate: 0 };
            let els = [el(s!("POSITION"), DXGI_FORMAT_R32G32B32_FLOAT, 0), el(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 12), el(s!("COLOR"), DXGI_FORMAT_R32G32B32A32_FLOAT, 20)];
            let mut layout = None; device.CreateInputLayout(&els, bytes(&vsb), Some(&mut layout))?;

            let mut cb = None;
            device.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() }, None, Some(&mut cb))?;

            let mut tex = None;
            device.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: aw, Height: ah, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() },
                Some(&D3D11_SUBRESOURCE_DATA { pSysMem: atlas.as_ptr() as _, SysMemPitch: aw * 4, SysMemSlicePitch: 0 }), Some(&mut tex))?;
            let mut srv = None; device.CreateShaderResourceView(&tex.unwrap(), None, Some(&mut srv))?;
            let mut sampler = None;
            device.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_POINT, AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP, AddressW: D3D11_TEXTURE_ADDRESS_CLAMP, MaxLOD: f32::MAX, ..Default::default() }, Some(&mut sampler))?;

            let mut bd = D3D11_BLEND_DESC::default();
            bd.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC { BlendEnable: true.into(), SrcBlend: D3D11_BLEND_ONE, DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD, SrcBlendAlpha: D3D11_BLEND_ONE, DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA, BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8 };
            let mut blend = None; device.CreateBlendState(&bd, Some(&mut blend))?;
            let ds = |on: bool| D3D11_DEPTH_STENCIL_DESC { DepthEnable: on.into(), DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ALL,
                DepthFunc: D3D11_COMPARISON_LESS_EQUAL, ..Default::default() };
            let mut depth_on = None; device.CreateDepthStencilState(&ds(true), Some(&mut depth_on))?;
            let mut depth_off = None; device.CreateDepthStencilState(&ds(false), Some(&mut depth_off))?;
            let mut raster = None;
            device.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(),
                ..Default::default() }, Some(&mut raster))?;

            let mut g = Gfx { device, ctx, swap, _dcomp: dcomp, _target: target, _visual: visual, depth: None, vb: None, vb_cap: 0,
                cb: cb.unwrap(), vs: vs.unwrap(), ps: ps.unwrap(), layout: layout.unwrap(), srv: srv.unwrap(), sampler: sampler.unwrap(),
                blend: blend.unwrap(), depth_on: depth_on.unwrap(), depth_off: depth_off.unwrap(), raster: raster.unwrap(), w, h };
            g.make_targets()?;
            Ok(g)
        }
    }

    fn make_targets(&mut self) -> Result<()> {
        unsafe {
            let mut depth = None;
            self.device.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: self.w, Height: self.h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_D16_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32, ..Default::default() },
                None, Some(&mut depth))?;
            let mut dsv = None; self.device.CreateDepthStencilView(&depth.unwrap(), None, Some(&mut dsv))?;
            self.depth = dsv;
        }
        Ok(())
    }

    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        if (w, h) == (self.w, self.h) { return Ok(()) }
        self.depth = None;
        unsafe { self.ctx.ClearState(); self.swap.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?; }
        self.w = w; self.h = h;
        self.make_targets()
    }

    /// draw `world` (depth-tested) then `overlay` (painter's order) over a transparent clear; logical size lw x lh
    pub fn frame(&mut self, world: &[Vertex], overlay: &[Vertex], lw: f32, lh: f32, sync: u32) -> Result<()> {
        unsafe {
            let n = world.len() + overlay.len();
            if n > self.vb_cap {
                self.vb_cap = n.next_power_of_two().max(4096);
                let mut vb = None;
                self.device.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: (self.vb_cap * size_of::<Vertex>()) as u32, Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() }, None, Some(&mut vb))?;
                self.vb = vb;
            }
            let vb = self.vb.as_ref().unwrap();
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(vb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))?;
            let dst = m.pData as *mut Vertex;
            std::ptr::copy_nonoverlapping(world.as_ptr(), dst, world.len());
            std::ptr::copy_nonoverlapping(overlay.as_ptr(), dst.add(world.len()), overlay.len());
            self.ctx.Unmap(vb, 0);
            self.ctx.Map(&self.cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))?;
            *(m.pData as *mut [f32; 4]) = [lw, lh, 0.0, 0.0];
            self.ctx.Unmap(&self.cb, 0);

            let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            let mut rtv = None; self.device.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
            let dsv = self.depth.as_ref().unwrap();
            self.ctx.ClearRenderTargetView(rtv.as_ref().unwrap(), &[0.0; 4]);
            self.ctx.ClearDepthStencilView(dsv, D3D11_CLEAR_DEPTH.0 as u32, 1.0, 0);
            self.ctx.OMSetRenderTargets(Some(&[rtv]), dsv);
            self.ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: self.w as f32, Height: self.h as f32, MaxDepth: 1.0, ..Default::default() }]));
            self.ctx.RSSetState(&self.raster);
            self.ctx.OMSetBlendState(&self.blend, None, 0xffffffff);
            self.ctx.IASetInputLayout(&self.layout);
            self.ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            let stride = size_of::<Vertex>() as u32;
            self.ctx.IASetVertexBuffers(0, 1, Some(&Some(vb.clone())), Some(&stride), Some(&0));
            self.ctx.VSSetShader(&self.vs, None);
            self.ctx.VSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            self.ctx.PSSetShader(&self.ps, None);
            self.ctx.PSSetShaderResources(0, Some(&[Some(self.srv.clone())]));
            self.ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            self.ctx.OMSetDepthStencilState(&self.depth_on, 0);
            if !world.is_empty() { self.ctx.Draw(world.len() as u32, 0) }
            self.ctx.OMSetDepthStencilState(&self.depth_off, 0);
            if !overlay.is_empty() { self.ctx.Draw(overlay.len() as u32, world.len() as u32) }

            self.swap.Present(sync, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }
}
