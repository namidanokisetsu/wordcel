use image::{DynamicImage, RgbaImage};
use windows::{
    core::Interface,
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
};
use wordcel_web::Result;

fn output(bounds: [i32; 4]) -> Result<(IDXGIAdapter1, IDXGIOutput1)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else {
                break;
            };
            for j in 0.. {
                let Ok(display) = adapter.EnumOutputs(j) else {
                    break;
                };
                let desc = display.GetDesc()?;
                let r = desc.DesktopCoordinates;
                if desc.AttachedToDesktop.as_bool()
                    && [r.left, r.top, r.right - r.left, r.bottom - r.top] == bounds
                {
                    return Ok((adapter, display.cast()?));
                }
            }
        }
    }
    Err("Display disconnected.".into())
}

pub(super) fn capture(bounds: [i32; 4]) -> Result<(DynamicImage, bool)> {
    let (adapter, display) = output(bounds)?;
    unsafe {
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let device = device.ok_or("Missing D3D11 device")?;
        let context = context.ok_or("Missing D3D11 context")?;
        let desktop = display.DuplicateOutput(&device)?;
        let rotation = desktop.GetDesc().Rotation;
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        desktop.AcquireNextFrame(300, &mut info, &mut resource)?;
        let result = read_frame(&device, &context, resource, rotation, bounds, info);
        desktop.ReleaseFrame()?;
        result
    }
}

fn read_frame(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    resource: Option<IDXGIResource>,
    rotation: DXGI_MODE_ROTATION,
    bounds: [i32; 4],
    info: DXGI_OUTDUPL_FRAME_INFO,
) -> Result<(DynamicImage, bool)> {
    let masked = info.ProtectedContentMaskedOut.as_bool();
    if info.LastPresentTime == 0 && !masked {
        return Err("Only the cursor changed.".into());
    }
    let texture: ID3D11Texture2D = resource.ok_or("Missing display texture")?.cast()?;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM || desc.Width == 0 || desc.Height == 0 {
        return Err("Unsupported desktop texture.".into());
    }
    desc.Usage = D3D11_USAGE_STAGING;
    desc.BindFlags = 0;
    desc.MiscFlags = 0;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    let mut stage = None;
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    let mut image = RgbaImage::new(desc.Width, desc.Height);
    unsafe {
        device.CreateTexture2D(&desc, None, Some(&mut stage))?;
        let stage = stage.ok_or("Cannot create CPU texture")?;
        context.CopyResource(&stage, &texture);
        context.Map(&stage, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let stride = mapped.RowPitch as usize;
        let width = desc.Width as usize * 4;
        if mapped.pData.is_null() || stride < width {
            context.Unmap(&stage, 0);
            return Err("Invalid frame stride.".into());
        }
        // Only the visible bytes of each row are initialized by the driver.
        for (i, row) in image.chunks_exact_mut(width).enumerate() {
            let src = mapped.pData.cast::<u8>().add(i * stride);
            row.copy_from_slice(std::slice::from_raw_parts(src, width));
        }
        context.Unmap(&stage, 0);
    }
    for p in image.pixels_mut() {
        p.0.swap(0, 2);
        p.0[3] = 255
    }
    let frame = DynamicImage::ImageRgba8(image);
    let frame = match rotation {
        DXGI_MODE_ROTATION_ROTATE90 => frame.rotate90(),
        DXGI_MODE_ROTATION_ROTATE180 => frame.rotate180(),
        DXGI_MODE_ROTATION_ROTATE270 => frame.rotate270(),
        _ => frame,
    };
    if frame.width() != bounds[2] as u32 || frame.height() != bounds[3] as u32 {
        return Err("Display changed.".into());
    }
    // DXGI already blacks out protected pixels. Keep the visible content and
    // use this frame alone when the compositor reports masked content.
    Ok((frame, !masked))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
    #[test]
    fn read_padded_texture_and_rotate() -> Result<()> {
        let (mut device, mut context) = (None, None);
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?
        };
        let device = device.unwrap();
        let context = context.unwrap();
        let desc = D3D11_TEXTURE2D_DESC {
            Width: 3,
            Height: 2,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            ..Default::default()
        };
        let pixels: [u8; 32] = [
            1, 2, 3, 0, 0, 0, 0, 0, 7, 8, 9, 0, 0, 0, 0, 0, 10, 11, 12, 0, 13, 14, 15, 0, 16, 17,
            18, 0, 0, 0, 0, 0,
        ];
        let input = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: 16,
            SysMemSlicePitch: 0,
        };
        let mut texture = None;
        unsafe { device.CreateTexture2D(&desc, Some(&input), Some(&mut texture))? };
        let texture = texture.unwrap();
        for (rotation, w, h, top_left) in [
            (DXGI_MODE_ROTATION_IDENTITY, 3, 2, [3, 2, 1, 255]),
            (DXGI_MODE_ROTATION_ROTATE90, 2, 3, [12, 11, 10, 255]),
            (DXGI_MODE_ROTATION_ROTATE180, 3, 2, [18, 17, 16, 255]),
            (DXGI_MODE_ROTATION_ROTATE270, 2, 3, [9, 8, 7, 255]),
        ] {
            let (frame, fallback) = read_frame(
                &device,
                &context,
                Some(texture.cast()?),
                rotation,
                [-800, 0, w, h],
                DXGI_OUTDUPL_FRAME_INFO {
                    LastPresentTime: 1,
                    ..Default::default()
                },
            )?;
            assert!(fallback);
            assert_eq!(frame.into_rgba8()[(0, 0)].0, top_left);
        }
        let (masked, fallback) = read_frame(
            &device,
            &context,
            Some(texture.cast()?),
            DXGI_MODE_ROTATION_IDENTITY,
            [0, 0, 3, 2],
            DXGI_OUTDUPL_FRAME_INFO {
                ProtectedContentMaskedOut: true.into(),
                ..Default::default()
            },
        )?;
        let masked = masked.into_rgba8();
        assert_eq!(masked[(0, 0)].0, [3, 2, 1, 255]);
        assert_eq!(masked[(1, 0)].0, [0, 0, 0, 255]);
        assert!(!fallback);
        Ok(())
    }
}
