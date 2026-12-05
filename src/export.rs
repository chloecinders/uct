use std::sync::Arc;
use std::sync::atomic::Ordering;

use uct_shared::Mapping;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::{IDXGIKeyedMutex, IDXGIResource};
use windows::core::{HRESULT, Interface};

struct SharedFrame {
    device: usize,
    width: u32,
    height: u32,
    texture: ID3D11Texture2D,
    mutex: IDXGIKeyedMutex,
}

pub struct Exporter {
    mapping: Arc<Mapping>,
    shared: Option<SharedFrame>,
}

impl Exporter {
    pub fn new(mapping: Arc<Mapping>) -> Self {
        Self {
            mapping,
            shared: None,
        }
    }

    pub fn on_frame(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        frame: &ID3D11Texture2D,
    ) {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { frame.GetDesc(&mut desc) };

        let stale = match &self.shared {
            Some(shared) => {
                shared.device != device.as_raw() as usize
                    || shared.width != desc.Width
                    || shared.height != desc.Height
            }
            None => true,
        };

        if stale {
            self.shared = None;

            match create_shared(device, &desc) {
                Ok((shared, handle)) => {
                    let header = self.mapping.header();
                    header.texture_handle.store(0, Ordering::Release);
                    header.width.store(shared.width, Ordering::Release);
                    header.height.store(shared.height, Ordering::Release);
                    header.texture_handle.store(handle, Ordering::Release);
                    header.texture_generation.fetch_add(1, Ordering::AcqRel);
                    self.shared = Some(shared);
                }

                Err(error) => {
                    eprintln!("creating the shared frame texture failed: {error}");
                    return;
                }
            }
        }

        let shared = self.shared.as_ref().unwrap();

        let acquired = [(0, 0), (1, 0), (0, 20)]
            .into_iter()
            .any(|(key, ms)| acquire(&shared.mutex, key, ms));

        if !acquired {
            return;
        }

        unsafe {
            context.CopyResource(&shared.texture, frame);
            let _ = shared.mutex.ReleaseSync(1);
        }
    }
}

fn create_shared(
    device: &ID3D11Device,
    frame: &D3D11_TEXTURE2D_DESC,
) -> windows::core::Result<(SharedFrame, u64)> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: frame.Width,
        Height: frame.Height,
        MipLevels: 1,
        ArraySize: 1,
        Format: frame.Format,
        SampleDesc: frame.SampleDesc,
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 as u32,
    };

    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
    let texture = texture.unwrap();
    let mutex: IDXGIKeyedMutex = texture.cast()?;
    let handle = unsafe { texture.cast::<IDXGIResource>()?.GetSharedHandle()? };

    Ok((
        SharedFrame {
            device: device.as_raw() as usize,
            width: frame.Width,
            height: frame.Height,
            texture,
            mutex,
        },
        handle.0 as u64,
    ))
}

pub fn acquire(mutex: &IDXGIKeyedMutex, key: u64, ms: u32) -> bool {
    let hr: HRESULT =
        unsafe { (Interface::vtable(mutex).AcquireSync)(Interface::as_raw(mutex), key, ms) };

    hr.0 == 0
}
