use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use uct_shared::{Header, HookStatus, Layout};
use windows::Win32::Foundation::{HANDLE, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    D3D_PRIMITIVE_TOPOLOGY, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_TYPELESS, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R10G10B10A2_TYPELESS,
    DXGI_FORMAT_R10G10B10A2_UNORM,
};
use windows::Win32::Graphics::Dxgi::{IDXGIKeyedMutex, IDXGISwapChain};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, IsIconic};
use windows::core::{HRESULT, Interface, PCSTR, s};

use crate::{input, log, mapping};

const SHADER: &str = r#"
struct VsOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; };

VsOut vs_main(uint id : SV_VertexID) {
    float2 uv = float2(id & 1, id >> 1);
    VsOut o;
    o.pos = float4(uv.x * 2 - 1, 1 - uv.y * 2, 0, 1);
    o.uv = uv;
    return o;
}

Texture2D tex : register(t0);
SamplerState smp : register(s0);

float4 ps_main(VsOut i) : SV_Target { return tex.Sample(smp, i.uv); }
"#;

struct Overlay {
    generation: u32,
    connection: u32,
    width: u32,
    height: u32,
    shared: ID3D11Texture2D,
    mutex: IDXGIKeyedMutex,
    local: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    has_frame: bool,
}

struct Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    depth: ID3D11DepthStencilState,
    sampler: ID3D11SamplerState,
    overlay: Option<Overlay>,
    frames: u64,
    logged_size: (u32, u32),
}

unsafe impl Send for Renderer {}

enum State {
    Uninit,
    Ready(Box<Renderer>),
    Failed,
}

static STATE: Mutex<State> = Mutex::new(State::Uninit);

pub fn shutdown() {
    input::set_active(false);
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = State::Uninit;
}

thread_local! {
    static GAME_WINDOWS: RefCell<Vec<(isize, bool)>> = const { RefCell::new(Vec::new()) };
}

fn is_game_swap_chain(swap_chain: &IDXGISwapChain) -> bool {
    let Ok(desc) = (unsafe { swap_chain.GetDesc() }) else {
        return false;
    };

    let hwnd = desc.OutputWindow;

    GAME_WINDOWS.with(|cache| {
        let mut cache = cache.borrow_mut();

        if let Some(&(_, is_game)) = cache.iter().find(|(cached, _)| *cached == hwnd.0 as isize) {
            return is_game;
        }

        let mut class = [0u16; 32];
        let len = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
        let is_game = String::from_utf16_lossy(&class[..len]) == "FFXIVGAME";

        log::write(&format!(
            "swap chain for window {:?} ({}x{}), {}",
            hwnd.0,
            desc.BufferDesc.Width,
            desc.BufferDesc.Height,
            if is_game {
                "the game window"
            } else {
                "not the game window, skipped"
            }
        ));

        if cache.len() >= 16 {
            cache.clear();
        }

        cache.push((hwnd.0 as isize, is_game));
        is_game
    })
}

pub fn on_present(swap_chain: *mut c_void) {
    let Some(swap_chain) = (unsafe { IDXGISwapChain::from_raw_borrowed(&swap_chain) }) else {
        return;
    };

    if !is_game_swap_chain(swap_chain) {
        return;
    }

    let mut state = STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    if let State::Ready(renderer) = &*state {
        let same_device = unsafe { swap_chain.GetDevice::<ID3D11Device>() }
            .map(|description| description.as_raw() == renderer.device.as_raw())
            .unwrap_or(false);

        if !same_device {
            log::write("the swap chain's device changed, recreating the renderer");
            *state = State::Uninit;
        }
    }

    if let State::Uninit = &*state {
        *state = match Renderer::new(swap_chain) {
            Ok(renderer) => {
                log::write("renderer created on the game's device");
                State::Ready(Box::new(renderer))
            }

            Err(e) => {
                log::write(&format!("creating the renderer failed: {e}"));

                if let Some(mapping) = mapping() {
                    mapping
                        .header()
                        .hook_status
                        .store(HookStatus::Failed as u32, Ordering::Release);
                }

                State::Failed
            }
        };
    }

    if let State::Ready(renderer) = &mut *state {
        if let Err(e) = renderer.frame(swap_chain) {
            log::write(&format!("drawing failed: {e}"));
        }
    }
}

impl Renderer {
    fn new(swap_chain: &IDXGISwapChain) -> windows::core::Result<Self> {
        unsafe {
            let device: ID3D11Device = swap_chain.GetDevice()?;
            let context = device.GetImmediateContext()?;
            let desc = swap_chain.GetDesc()?;
            input::install(desc.OutputWindow);

            let vs_code = compile(s!("vs_main"), s!("vs_4_0"))?;
            let ps_code = compile(s!("ps_main"), s!("ps_4_0"))?;
            let mut vs = None;
            device.CreateVertexShader(blob_bytes(&vs_code), None, Some(&mut vs))?;
            let mut ps = None;
            device.CreatePixelShader(blob_bytes(&ps_code), None, Some(&mut ps))?;

            let mut blend_desc = D3D11_BLEND_DESC::default();
            blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };

            let mut blend = None;
            device.CreateBlendState(&blend_desc, Some(&mut blend))?;

            let raster_desc = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                DepthClipEnable: true.into(),
                ..Default::default()
            };
            let mut raster = None;
            device.CreateRasterizerState(&raster_desc, Some(&mut raster))?;

            let depth_desc = D3D11_DEPTH_STENCIL_DESC {
                DepthEnable: false.into(),
                StencilEnable: false.into(),
                ..Default::default()
            };
            let mut depth = None;
            device.CreateDepthStencilState(&depth_desc, Some(&mut depth))?;

            let sampler_desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_POINT,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            device.CreateSamplerState(&sampler_desc, Some(&mut sampler))?;

            Ok(Self {
                device,
                context,
                vs: vs.unwrap(),
                ps: ps.unwrap(),
                blend: blend.unwrap(),
                raster: raster.unwrap(),
                depth: depth.unwrap(),
                sampler: sampler.unwrap(),
                overlay: None,
                frames: 0,
                logged_size: (0, 0),
            })
        }
    }

    fn frame(&mut self, swap_chain: &IDXGISwapChain) -> windows::core::Result<()> {
        if !crate::connected() {
            input::set_active(false);
            return Ok(());
        }

        let Some(mapping) = mapping() else {
            input::set_active(false);
            return Ok(());
        };

        let header = mapping.header();

        if self.frames == 0 {
            header
                .hook_status
                .store(HookStatus::Hooked as u32, Ordering::Release);
        }

        self.frames += 1;

        let now = unsafe { GetTickCount64() };
        let heartbeat = header.heartbeat_ms.load(Ordering::Acquire);

        if now.saturating_sub(heartbeat) > 2000 {
            input::set_active(false);
            return Ok(());
        }

        self.sync_overlay(header);
        let Some(overlay) = &mut self.overlay else {
            input::set_active(false);
            return Ok(());
        };

        if acquire(&overlay.mutex, 1) {
            unsafe {
                self.context.CopyResource(&overlay.local, &overlay.shared);
                let _ = overlay.mutex.ReleaseSync(0);
            }

            overlay.has_frame = true;
        }

        if !overlay.has_frame || header.hidden.load(Ordering::Acquire) != 0 {
            input::set_active(false);
            return Ok(());
        }

        let back_buffer: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0)? };
        let mut bb = D3D11_TEXTURE2D_DESC::default();
        unsafe { back_buffer.GetDesc(&mut bb) };

        let minimized = unsafe { swap_chain.GetDesc() }
            .map(|description| unsafe { IsIconic(description.OutputWindow) }.as_bool())
            .unwrap_or(false);

        if !minimized {
            header.bb_width.store(bb.Width, Ordering::Release);
            header.bb_height.store(bb.Height, Ordering::Release);
        }

        let (width, height) = (overlay.width as i32, overlay.height as i32);
        let (x, y) = match Layout::from_u32(header.layout.load(Ordering::Acquire)) {
            Layout::TopBar => (0, 0),
            Layout::BottomBar => (0, (bb.Height as i32 - height).max(0)),
            Layout::Panel => (
                header
                    .pos_x
                    .load(Ordering::Acquire)
                    .clamp(0, (bb.Width as i32 - width).max(0)),
                header
                    .pos_y
                    .load(Ordering::Acquire)
                    .clamp(0, (bb.Height as i32 - height).max(0)),
            ),
        };

        if (bb.Width, bb.Height) != self.logged_size {
            self.logged_size = (bb.Width, bb.Height);
            log::write(&format!(
                "drawing into a {}x{} back buffer (format {}), overlay at {x},{y}",
                bb.Width, bb.Height, bb.Format.0
            ));
        }

        input::set_overlay(
            RECT {
                left: x,
                top: y,
                right: x + width,
                bottom: y + height,
            },
            (bb.Width as i32, bb.Height as i32),
        );

        let rtv_desc = typed_format(bb.Format).map(|format| D3D11_RENDER_TARGET_VIEW_DESC {
            Format: format,
            ViewDimension: if bb.SampleDesc.Count > 1 {
                D3D11_RTV_DIMENSION_TEXTURE2DMS
            } else {
                D3D11_RTV_DIMENSION_TEXTURE2D
            },
            ..Default::default()
        });

        let mut rtv = None;

        unsafe {
            self.device.CreateRenderTargetView(
                &back_buffer,
                rtv_desc.as_ref().map(|description| description as *const _),
                Some(&mut rtv),
            )?
        };

        let rtv = rtv.unwrap();
        let srv = overlay.srv.clone();

        let saved = SavedState::capture(&self.context);

        unsafe {
            let ctx = &self.context;
            ctx.OMSetRenderTargets(Some(&[Some(rtv)]), None::<&ID3D11DepthStencilView>);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: x as f32,
                TopLeftY: y as f32,
                Width: width as f32,
                Height: height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));

            ctx.RSSetState(&self.raster);
            ctx.OMSetBlendState(&self.blend, Some(&[0.0; 4]), 0xffff_ffff);
            ctx.OMSetDepthStencilState(&self.depth, 0);
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.VSSetShader(&self.vs, None);
            ctx.HSSetShader(None::<&ID3D11HullShader>, None);
            ctx.DSSetShader(None::<&ID3D11DomainShader>, None);
            ctx.GSSetShader(None::<&ID3D11GeometryShader>, None);
            ctx.PSSetShader(&self.ps, None);
            ctx.PSSetShaderResources(0, Some(&[Some(srv)]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.Draw(4, 0);
        }
        saved.restore(&self.context);

        input::set_active(true);
        header.hook_frames.store(self.frames, Ordering::Release);
        header
            .hook_status
            .store(HookStatus::Drawing as u32, Ordering::Release);
        Ok(())
    }

    fn sync_overlay(&mut self, header: &Header) {
        let generation = header.texture_generation.load(Ordering::Acquire);
        let connection = crate::connection();

        if self
            .overlay
            .as_ref()
            .map(|overlay| (overlay.generation, overlay.connection))
            == Some((generation, connection))
        {
            return;
        }

        self.overlay = None;
        let handle = header.texture_handle.load(Ordering::Acquire);

        if handle == 0 {
            return;
        }

        match self.open_overlay(handle, generation) {
            Ok(overlay) => {
                log::write(&format!(
                    "opened the overlay texture ({}x{})",
                    overlay.width, overlay.height
                ));
                self.overlay = Some(overlay);
            }

            Err(e) => log::write(&format!("opening the overlay texture failed: {e}")),
        }
    }

    fn open_overlay(&self, handle: u64, generation: u32) -> windows::core::Result<Overlay> {
        unsafe {
            let mut shared: Option<ID3D11Texture2D> = None;
            self.device
                .OpenSharedResource(HANDLE(handle as *mut c_void), &mut shared)?;
            let shared = shared.unwrap();
            let mutex: IDXGIKeyedMutex = shared.cast()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            shared.GetDesc(&mut desc);

            let local_desc = D3D11_TEXTURE2D_DESC {
                MiscFlags: 0,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..desc
            };

            let mut local = None;
            self.device
                .CreateTexture2D(&local_desc, None, Some(&mut local))?;
            let local = local.unwrap();
            let mut srv = None;
            self.device
                .CreateShaderResourceView(&local, None, Some(&mut srv))?;

            Ok(Overlay {
                generation,
                connection: crate::connection(),
                width: desc.Width,
                height: desc.Height,
                shared,
                mutex,
                local,
                srv: srv.unwrap(),
                has_frame: false,
            })
        }
    }
}

fn acquire(mutex: &IDXGIKeyedMutex, key: u64) -> bool {
    let hr: HRESULT =
        unsafe { (Interface::vtable(mutex).AcquireSync)(Interface::as_raw(mutex), key, 0) };
    hr.0 == 0
}

fn typed_format(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    match format {
        DXGI_FORMAT_R8G8B8A8_TYPELESS => Some(DXGI_FORMAT_R8G8B8A8_UNORM),
        DXGI_FORMAT_B8G8R8A8_TYPELESS => Some(DXGI_FORMAT_B8G8R8A8_UNORM),
        DXGI_FORMAT_R10G10B10A2_TYPELESS => Some(DXGI_FORMAT_R10G10B10A2_UNORM),
        _ => None,
    }
}

fn compile(entry: PCSTR, target: PCSTR) -> windows::core::Result<ID3DBlob> {
    let mut code = None;
    let mut errors = None;
    let result = unsafe {
        D3DCompile(
            SHADER.as_ptr() as *const c_void,
            SHADER.len(),
            None,
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };

    if let Some(errors) = &errors {
        log::write(&format!(
            "shader compiler: {}",
            String::from_utf8_lossy(blob_bytes(errors))
        ));
    }

    result.map(|()| code.unwrap())
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize())
    }
}

struct SavedState {
    rtvs: [Option<ID3D11RenderTargetView>; 8],
    dsv: Option<ID3D11DepthStencilView>,
    viewports: Vec<D3D11_VIEWPORT>,
    scissors: Vec<RECT>,
    raster: Option<ID3D11RasterizerState>,
    blend: Option<ID3D11BlendState>,
    blend_factor: [f32; 4],
    sample_mask: u32,
    depth: Option<ID3D11DepthStencilState>,
    stencil_ref: u32,
    input_layout: Option<ID3D11InputLayout>,
    topology: D3D_PRIMITIVE_TOPOLOGY,
    vs: Option<ID3D11VertexShader>,
    hs: Option<ID3D11HullShader>,
    ds: Option<ID3D11DomainShader>,
    gs: Option<ID3D11GeometryShader>,
    ps: Option<ID3D11PixelShader>,
    ps_srv: [Option<ID3D11ShaderResourceView>; 1],
    ps_sampler: [Option<ID3D11SamplerState>; 1],
}

impl SavedState {
    fn capture(ctx: &ID3D11DeviceContext) -> Self {
        unsafe {
            let mut saved = SavedState {
                rtvs: Default::default(),
                dsv: None,
                viewports: Vec::new(),
                scissors: Vec::new(),
                raster: ctx.RSGetState().ok(),
                blend: None,
                blend_factor: [0.0; 4],
                sample_mask: 0,
                depth: None,
                stencil_ref: 0,
                input_layout: ctx.IAGetInputLayout().ok(),
                topology: ctx.IAGetPrimitiveTopology(),
                vs: None,
                hs: None,
                ds: None,
                gs: None,
                ps: None,
                ps_srv: Default::default(),
                ps_sampler: Default::default(),
            };

            ctx.OMGetRenderTargets(Some(&mut saved.rtvs), Some(&mut saved.dsv));

            let mut count = D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE;
            saved.viewports = vec![D3D11_VIEWPORT::default(); count as usize];
            ctx.RSGetViewports(&mut count, Some(saved.viewports.as_mut_ptr()));
            saved.viewports.truncate(count as usize);

            let mut count = D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE;
            saved.scissors = vec![RECT::default(); count as usize];
            ctx.RSGetScissorRects(&mut count, Some(saved.scissors.as_mut_ptr()));
            saved.scissors.truncate(count as usize);

            ctx.OMGetBlendState(
                Some(&mut saved.blend),
                Some(&mut saved.blend_factor),
                Some(&mut saved.sample_mask),
            );
            ctx.OMGetDepthStencilState(Some(&mut saved.depth), Some(&mut saved.stencil_ref));
            ctx.VSGetShader(&mut saved.vs, None, None);
            ctx.HSGetShader(&mut saved.hs, None, None);
            ctx.DSGetShader(&mut saved.ds, None, None);
            ctx.GSGetShader(&mut saved.gs, None, None);
            ctx.PSGetShader(&mut saved.ps, None, None);
            ctx.PSGetShaderResources(0, Some(&mut saved.ps_srv));
            ctx.PSGetSamplers(0, Some(&mut saved.ps_sampler));
            saved
        }
    }

    fn restore(self, ctx: &ID3D11DeviceContext) {
        unsafe {
            ctx.OMSetRenderTargets(Some(&self.rtvs), self.dsv.as_ref());
            ctx.RSSetViewports(Some(&self.viewports));
            ctx.RSSetScissorRects(Some(&self.scissors));
            ctx.RSSetState(self.raster.as_ref());
            ctx.OMSetBlendState(
                self.blend.as_ref(),
                Some(&self.blend_factor),
                self.sample_mask,
            );
            ctx.OMSetDepthStencilState(self.depth.as_ref(), self.stencil_ref);
            ctx.IASetInputLayout(self.input_layout.as_ref());
            ctx.IASetPrimitiveTopology(self.topology);
            ctx.VSSetShader(self.vs.as_ref(), None);
            ctx.HSSetShader(self.hs.as_ref(), None);
            ctx.DSSetShader(self.ds.as_ref(), None);
            ctx.GSSetShader(self.gs.as_ref(), None);
            ctx.PSSetShader(self.ps.as_ref(), None);
            ctx.PSSetShaderResources(0, Some(&self.ps_srv));
            ctx.PSSetSamplers(0, Some(&self.ps_sampler));
        }
    }
}
