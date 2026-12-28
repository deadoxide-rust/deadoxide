//! Installed-map GPU acceptance: cache reuse, dirty mutation and zoom changes.
use super::*;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;

fn read_rgba(gfx: &Gfx, texture: &wgpu::Texture, size: (u32, u32)) -> anyhow::Result<Vec<u8>> {
    let stride = (size.0 * 4).div_ceil(256) * 256;
    let buffer = gfx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("FBO trace readback"),
        size: u64::from(stride) * u64::from(size.1),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gfx.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: Some(size.1),
            },
        },
        texture.size(),
    );
    gfx.queue.submit([enc.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.expect("FBO trace readback"));
    gfx.device.poll(wgpu::PollType::wait_indefinitely())?;
    let data = slice.get_mapped_range()?;
    let mut pixels = Vec::with_capacity((size.0 * size.1 * 4) as usize);
    for row in data.chunks_exact(stride as usize) {
        pixels.extend_from_slice(&row[..(size.0 * 4) as usize]);
    }
    Ok(pixels)
}

fn render(
    gfx: &mut Gfx,
    texture: &wgpu::Texture,
    cam: Camera,
    center: [f32; 2],
    max_z: i32,
) -> anyhow::Result<()> {
    let view = texture.create_view(&Default::default());
    let mut enc = gfx.device.create_command_encoder(&Default::default());
    let depth = gfx
        .world_depth
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("missing FBO renderer"))?;
    depth
        .draw(
            &gfx.device,
            &gfx.queue,
            &mut enc,
            &view,
            (texture.width(), texture.height()),
            cam,
            center,
            max_z,
            gfx.clear,
        )
        .map_err(anyhow::Error::msg)?;
    depth
        .draw_translucent(&mut enc, &view)
        .map_err(anyhow::Error::msg)?;
    gfx.queue.submit([enc.finish()]);
    gfx.device.poll(wgpu::PollType::wait_indefinitely())?;
    Ok(())
}

fn stable_frame(
    gfx: &mut Gfx,
    target: &wgpu::Texture,
    cam: Camera,
    center: [f32; 2],
    z: i32,
) -> anyhow::Result<Vec<u8>> {
    // Builds are budgeted. Wait for a stable admitted working set, not for a
    // hard-coded number of cache misses. Oversized groups can use direct path.
    for _ in 0..64 {
        let a = gfx.world_depth.as_ref().unwrap().cache_stats();
        render(gfx, target, cam, center, z)?;
        let b = gfx.world_depth.as_ref().unwrap().cache_stats();
        if b.builds == a.builds && b.hits > a.hits {
            let pixels = read_rgba(gfx, target, (target.width(), target.height()))?;
            render(gfx, target, cam, center, z)?;
            let after = gfx.world_depth.as_ref().unwrap().cache_stats();
            anyhow::ensure!(
                after.builds == b.builds && after.hits > b.hits,
                "stationary cache rebuilt"
            );
            anyhow::ensure!(
                pixels == read_rgba(gfx, target, (target.width(), target.height()))?,
                "stationary cache changed output pixels"
            );
            return Ok(pixels);
        }
    }
    anyhow::bail!("chunk cache did not reach a reusable stationary state")
}

fn write_png(path: &str, size: (u32, u32), rgba: &[u8]) -> anyhow::Result<()> {
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(path)?),
        size.0,
        size.1,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(rgba)?;
    Ok(())
}

pub fn run(
    root: &std::path::Path,
    scene: &mut Scene,
    player: Player,
    mut cam: Camera,
) -> anyhow::Result<()> {
    let flags = StaticRenderFlags::load(root).map_err(anyhow::Error::msg)?;
    let mut squares: Vec<_> = scene
        .meta
        .iter()
        .map(|&(x, y, z, _)| (x, y, z))
        .filter(|p| p.2 == player.z)
        .collect();
    squares.sort_unstable();
    squares.dedup();
    squares
        .sort_by_key(|&(x, y, _)| ((x as f32 - player.x).hypot(y as f32 - player.y) * 100.) as i32);
    let doors: Vec<_> = squares
        .into_iter()
        .filter_map(|start| {
            [
                IsoDirections::N,
                IsoDirections::W,
                IsoDirections::S,
                IsoDirections::E,
            ]
            .into_iter()
            .filter_map(|d| scene.door_in_direction(start, d).ok().flatten())
            .find(|d| !d.open && d.outcome == zomboid_scene::scene::DoorOutcome::Toggle)
        })
        .collect();
    let opaque = |scene: &Scene, door: &DoorTarget| {
        scene
            .fbo_object_info(door.square, door.object_index, &flags)
            .is_some_and(|i| {
                matches!(
                    i.layer,
                    StaticRenderLayer::Floor
                        | StaticRenderLayer::MinusFloor
                        | StaticRenderLayer::MinusFloorSE
                )
            })
    };
    let target = doors
        .iter()
        .find(|d| opaque(scene, d))
        .or_else(|| doors.first())
        .copied()
        .ok_or_else(|| {
            anyhow::anyhow!("no admitted ordinary closed door in resident FBO fixture")
        })?;
    let was_opaque = opaque(scene, &target);
    let dynamic_target = doors.iter().find(|d| !opaque(scene, d)).copied();
    let (x, y, z) = target.square;
    let center = [x as f32 + 0.5, y as f32 + 0.5];
    cam.center = iso(center[0], center[1], z);
    cam.center[1] -= CAM_OVER_FEET;
    cam.zoom = 1.;
    cam.max_level = (z - scene.min_level).max(0) as usize;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let (adapter, device, queue) = init_device(&instance, None)?;
    println!(
        "FBO TRACE GPU {} door {:?} opaque={was_opaque}",
        adapter.get_info().name,
        target.square
    );
    let mut gfx = Gfx::new(
        device,
        queue,
        wgpu::TextureFormat::Rgba8Unorm,
        scene,
        true,
        root,
        true,
    )
    .map_err(anyhow::Error::msg)?;
    let size = (1280, 720);
    let texture = gfx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("FBO trace world"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    // Regression: the real character pass must preserve world depth for
    // the following translucent pass (windows, curtains, vegetation, etc.).
    // Compare with the identical world-only frame outside the model's area.
    {
        let mut local = cam;
        let human = DesktopPlayer::new(root, scene, player, None).map_err(anyhow::Error::msg)?;
        let position = human.position();
        let wc = [position.x, position.y];
        local.center = iso(wc[0], wc[1], position.z.floor() as i32);
        local.center[1] -= CAM_OVER_FEET;
        let pz = position.z.floor() as i32;
        local.max_level = (pz - scene.min_level).max(0) as usize;
        let world = stable_frame(&mut gfx, &texture, local, wc, pz)?;
        let mut renderer = human
            .renderer(&gfx.device, &gfx.queue, gfx.format)
            .map_err(anyhow::Error::msg)?;
        let view = texture.create_view(&Default::default());
        gfx.draw_player(&view, size, local, scene, &[], &human, &mut renderer)
            .map_err(anyhow::Error::msg)?;
        gfx.device.poll(wgpu::PollType::wait_indefinitely())?;
        let with_player = read_rgba(&gfx, &texture, size)?;
        write_png("target/fbo-world-with-player.png", size, &with_player)?;
        let mut inside = 0;
        let mut outside = 0;
        for (index, (a, b)) in world
            .as_chunks::<4>()
            .0
            .iter()
            .zip(with_player.as_chunks::<4>().0.iter())
            .enumerate()
        {
            if a == b {
                continue;
            }
            let x = index % size.0 as usize;
            let y = index / size.0 as usize;
            if x.abs_diff(size.0 as usize / 2) <= 128 && y.abs_diff(size.1 as usize / 2) <= 160 {
                inside += 1;
            } else {
                outside += 1;
            }
        }
        println!("FBO PLAYER DEPTH changed inside={inside} outside={outside}");
        anyhow::ensure!(inside > 0, "character did not alter the rendered world");
        anyhow::ensure!(
            outside == 0,
            "character pass corrupted translucent world pixels outside model: {outside}"
        );
    }
    let before = stable_frame(&mut gfx, &texture, cam, center, z)?;
    let stats = gfx.world_depth.as_ref().unwrap().cache_stats();
    anyhow::ensure!(
        stats.builds > 0 && stats.hits > 0,
        "no real cache builds/hits"
    );
    let cached = gfx
        .world_depth
        .as_ref()
        .unwrap()
        .is_cached_square(target.square);
    anyhow::ensure!(
        !was_opaque || cached,
        "selected opaque door is not in an admitted cached group"
    );
    write_png("target/fbo-closed.png", size, &before)?;
    println!("FBO STATIONARY OK {stats:?}");
    println!(
        "GPU PAGES {:?}",
        gfx.world_depth.as_ref().unwrap().page_stats()
    );
    // Exact native door state and sprite mutation, no synthetic fixture or
    // change of camera. The cached opaque group must become dirty.
    scene.toggle_door(target).map_err(anyhow::Error::msg)?;
    gfx.set_instances(scene);
    if let Some(e) = gfx.depth_error.take() {
        anyhow::bail!("dirty FBO sync: {e}");
    }
    let after = stable_frame(&mut gfx, &texture, cam, center, z)?;
    let changed = gfx.world_depth.as_ref().unwrap().cache_stats();
    if was_opaque {
        anyhow::ensure!(
            changed.builds > stats.builds,
            "opaque door mutation failed to invalidate raster"
        );
    } else {
        // A door with the original Translucent flag is never in a static
        // raster. Moving that object need not invalidate unrelated FBOs.
        println!("door is in translucent pass; raster invalidation not required");
    }
    anyhow::ensure!(
        before != after,
        "door mutation did not change rendered pixels"
    );
    write_png("target/fbo-open.png", size, &after)?;
    println!(
        "FBO MUTATION OK builds {} -> {}",
        stats.builds, changed.builds
    );
    // Independently exercise a door in the original dynamic pass, where
    // a pixel change does not itself imply a dirty opaque chunk.
    if let Some(dynamic) = dynamic_target {
        let (x, y, z) = dynamic.square;
        let center = [x as f32 + 0.5, y as f32 + 0.5];
        cam.center = iso(center[0], center[1], z);
        cam.center[1] -= CAM_OVER_FEET;
        cam.max_level = (z - scene.min_level).max(0) as usize;
        let before = stable_frame(&mut gfx, &texture, cam, center, z)?;
        let a = gfx.world_depth.as_ref().unwrap().cache_stats();
        scene.toggle_door(dynamic).map_err(anyhow::Error::msg)?;
        gfx.set_instances(scene);
        if let Some(e) = gfx.depth_error.take() {
            anyhow::bail!("dynamic FBO sync: {e}");
        }
        let after = stable_frame(&mut gfx, &texture, cam, center, z)?;
        let b = gfx.world_depth.as_ref().unwrap().cache_stats();
        anyhow::ensure!(
            before != after,
            "translucent door mutation did not change rendered pixels"
        );
        if !opaque(scene, &dynamic) {
            anyhow::ensure!(
                b.builds == a.builds,
                "translucent-only door mutation rebuilt an opaque raster"
            );
        }
        write_png("target/fbo-translucent-open.png", size, &after)?;
        println!(
            "FBO TRANSLUCENT MUTATION OK {:?} builds {} -> {}",
            dynamic.square, a.builds, b.builds
        );
    }
    if let Some((_, _, window)) = scene.find_window_fixture() {
        let (x, y, z) = window.square;
        let wc = [x as f32 + 0.5, y as f32 + 0.5];
        cam.center = iso(wc[0], wc[1], z);
        cam.center[1] -= CAM_OVER_FEET;
        cam.max_level = (z - scene.min_level).max(0) as usize;
        let before = stable_frame(&mut gfx, &texture, cam, wc, z)?;
        write_png("target/fbo-window-before.png", size, &before)?;
        println!(
            "FBO WINDOW {:?} north={} open={} {:?}",
            window.square,
            window.north,
            window.open,
            scene.fbo_object_info(window.square, window.object_index, &flags)
        );
        scene.toggle_window(window).map_err(anyhow::Error::msg)?;
        gfx.set_instances(scene);
        if let Some(e) = gfx.depth_error.take() {
            anyhow::bail!("window FBO sync: {e}");
        }
        let after = stable_frame(&mut gfx, &texture, cam, wc, z)?;
        write_png("target/fbo-window-after.png", size, &after)?;
        let changed = before
            .as_chunks::<4>()
            .0
            .iter()
            .zip(after.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a != b)
            .count();
        println!("FBO WINDOW changed pixels {changed}");
        anyhow::ensure!(
            changed > 0,
            "window mutation did not change rendered pixels"
        );
    }
    // Another resolution key (original high-res chunk texture option).
    gfx.world_depth.as_mut().unwrap().set_fbo_high_res(true);
    cam.center = iso(center[0], center[1], z);
    cam.center[1] -= CAM_OVER_FEET;
    cam.zoom = 1.5;
    let zoomed = stable_frame(&mut gfx, &texture, cam, center, z)?;
    write_png("target/fbo-high-res.png", size, &zoomed)?;
    println!(
        "FBO ZOOM OK {:?}",
        gfx.world_depth.as_ref().unwrap().cache_stats()
    );
    println!("FBO TRACE OK");
    Ok(())
}
