#!/usr/bin/env python3
"""Smoke test the original PZPopMan JNI without loading the game or its saves.

The probe passes the original cell's raw lot-header intensities and map
chunkdata, with SandboxOptions constructor defaults. It deliberately does not
claim the full-world Voronoi-adjusted distribution or an exact random count.
"""
import argparse
import os
import pathlib
import struct
import subprocess
import tempfile
import time
import xml.etree.ElementTree as ET


def pack(fmt, *values):
    return struct.pack(">" + fmt, *values)


def string(value):
    data = str(value).encode("utf-8")
    return pack("i", len(data)) + data


def probe(root, cell_x, cell_y, javac):
    maps = root / "media/maps/Muldraugh, KY"
    header = maps / f"{cell_x}_{cell_y}.lotheader"
    chunkdata = maps / f"chunkdata_{cell_x}_{cell_y}.bin"
    raw = header.read_bytes()
    assert raw[:4] == b"LOTH" and len(raw) >= 1024
    assert chunkdata.is_file()
    intensities = raw[-1024:]
    clothing = ET.parse(root / "media/clothing/clothing.xml").getroot()
    # PersistentOutfits.initOutfitList: female first, then male, sorted by name.
    # Custom Lua outfits are deliberately not included in this isolated probe.
    outfits = list(dict.fromkeys(
        name.lower()
        for sex in ("m_FemaleOutfits", "m_MaleOutfits")
        for name in sorted(outfit.findtext("m_Name") for outfit in clothing.findall(sex))
    ))
    assert outfits
    java, library = (
        ("jre64/bin/java.exe", "PZPopMan64.dll") if os.name == "nt"
        else ("jre64/bin/java", "natives/libPZPopMan64.so")
    )

    def payload(parent, world, no_save): return (
        pack("5i", 0x505a5031, cell_x, cell_y, 1, 1)
        + string("Sandbox") + string(parent) + string(world)
        + pack("??ii?", False, no_save, 1, 4, False)
        + pack("3i", 1, cell_x, cell_y)
        + string(chunkdata)
        + pack("i", 1024)
        + b"".join(
            pack("5i", cell_x, cell_y, x, y, intensities[x * 32 + y])
            for y in range(32) for x in range(32)
        )
        + pack("3fi4fi2f", 0.65, 1.0, 1.5, 28, 72.0, 16.0, 0.1, 12.0, 100, 0.0, 255.0)
        + pack("i", len(outfits))
        + b"".join(map(string, outfits))
        + pack("i", 0)
    )
    src = pathlib.Path(__file__).resolve().parent
    with tempfile.TemporaryDirectory(prefix="deadoxide-population-probe-") as temp:
        subprocess.run(
            [javac, "--release", "17", "-d", temp, *map(str, src.rglob("*.java"))],
            check=True,
        )
        with subprocess.Popen(
            [
                str(root / java),
                "--enable-native-access=ALL-UNNAMED", "-cp", temp,
                "PopulationBridgeMain", str(root / library),
            ],
            cwd=temp, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        ) as child:
            try:
                def send(data):
                    child.stdin.write(data)
                    child.stdin.flush()

                def read(n):
                    result = child.stdout.read(n)
                    if len(result) != n:
                        raise RuntimeError(f"short native response: {len(result)}/{n}")
                    return result

                def ack():
                    if read(1) != b"\0":
                        raise RuntimeError("invalid native acknowledgement")

                def call(data):
                    send(data)
                    ack()

                def tick(op, age):
                    if op == 4:
                        # Original MapCollisionData.Sync worker runs at 10 Hz.
                        time.sleep(0.11)
                    send(pack("Bfd", op, 1.0, age))
                    n, = struct.unpack(">i", read(4))
                    assert 0 <= n < 1000000
                    records = list(struct.iter_unpack(">3fB5i", read(n * 33)))
                    ack()
                    return records

                world = pathlib.Path(temp) / "Saves" / "world"
                for folder in ("chunkdata", "zpop"):
                    (world / folder).mkdir(parents=True)
                send(payload(world.parent, world.name, False))
                assert read(4) == pack("i", 0x505a5031)
                for y in range(cell_y * 32, (cell_y + 1) * 32):
                    for x in range(cell_x * 32, (cell_x + 1) * 32):
                        call(pack("Bii?", 1, x, y, True))
                call(pack("B5i", 3, 1, cell_x * 32, cell_y * 32, 32, 32))
                records = tick(12, 0.01)
                assert records, "original native population was empty"
                ids = {record[-1] for record in records}
                assert len(ids) == len(records) and 0 not in ids
                assert all(
                    cell_x * 256 <= x < (cell_x + 1) * 256
                    and cell_y * 256 <= y < (cell_y + 1) * 256
                    and z == 0.0 and 0 <= direction < 8
                    for x, y, z, direction, *_ in records
                )
                # Native ID registration of one real zombie uses its returned ID.
                x, y, z, direction, outfit, state, _, _, persistent_id = records[0]
                send(pack("B3fB3i", 5, x, y, z, direction, outfit, state, persistent_id))
                registered_id, = struct.unpack(">i", read(4))
                ack()
                assert registered_id == persistent_id
                call(pack("Biii3f", 8, 1, registered_id, state, x, y, z))
                next_records = tick(4, 0.011)
                assert not ids.intersection(record[-1] for record in next_records)
                # ZombiePopulationManager.removeChunkFromWorld queues unload,
                # n_addZombie, then IsoZombie.removeFromWorld calls releaseZombie.
                # Use an actual emitted zombie and preserve its original identity.
                cx, cy = int(x // 8), int(y // 8)
                call(pack("Bii?", 1, cx, cy, False))
                call(pack("B3fB5i", 7, x, y, z, direction, outfit, state,
                          -2147483648, -2147483648, registered_id))
                call(pack("Bi", 6, registered_id))
                unloaded_records = tick(4, 0.012) + tick(4, 0.013)
                assert all(record[-1] != registered_id for record in unloaded_records), (
                    "virtual zombie appeared while its chunk was unloaded"
                )
                call(pack("Bii?", 1, cx, cy, True))
                reloaded_records = tick(4, 0.014) + tick(4, 0.015)
                matching = [record for record in reloaded_records if record[-1] == registered_id]
                assert len(matching) == 1, ("expected original persistent ID exactly once", matching)
                assert int(matching[0][0] // 8) == cx and int(matching[0][1] // 8) == cy
                assert matching[0][2] == z
                assert matching[0] == records[0], ("stationary native record changed", matching[0], records[0])
                # what the game holds as IsoZombie: every record, registered, then ZombiePopulationManager.updateRealZombies
                real = []
                for rx, ry, rz, rdir, routfit, rstate, _, _, rid in records:
                    send(pack("B3fB3i", 5, rx, ry, rz, rdir, routfit, rstate, rid))
                    assert struct.unpack(">i", read(4))[0] == rid
                    ack()
                    real.append((rid, rstate, rx, ry, rz))
                call(pack("Bi", 8, len(real)) + b"".join(pack("2i", *r[:2]) for r in real)
                     + b"".join(pack("3f", *r[2:]) for r in real))
                call(pack("B", 13))
                send(b"\0")
                assert child.wait(timeout=10) == 0
                files = {f.relative_to(world).as_posix(): f.read_bytes() for f in world.rglob("*") if f.is_file()}
                print("saved:", {name: len(data) for name, data in files.items()})
                print(
                    f"cell={cell_x}_{cell_y} raw_intensity_sum={sum(intensities)} "
                    f"outfits={len(outfits)} generated={len(records)} unique_ids={len(ids)} "
                    f"registered_id={registered_id} next_records={len(next_records)}"
                )
                print("first_native_record=", records[0])
                print(f"unload_chunk={cx},{cy} unloaded_records={len(unloaded_records)} "
                      f"reload_records={len(reloaded_records)} returned_id={matching[0][-1]} "
                      f"returned_record={matching[0]}")
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait()
        # the save read back: the same zombies, under the same identities; with Core.noSave nothing is written
        for no_save in (True, False):
            with subprocess.Popen(
                [str(root / java), "--enable-native-access=ALL-UNNAMED", "-cp", temp, "PopulationBridgeMain",
                 str(root / library)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, cwd=temp,
            ) as child:
                send(payload(world.parent, world.name, no_save))
                assert read(4) == pack("i", 0x505a5031)
                for y in range(cell_y * 32, (cell_y + 1) * 32):
                    for x in range(cell_x * 32, (cell_x + 1) * 32):
                        call(pack("Bii?", 1, x, y, True))
                call(pack("B5i", 3, 1, cell_x * 32, cell_y * 32, 32, 32))
                passes = [tick(12, 0.02)] + [tick(4, 0.021 + i * 0.001) for i in range(5)]
                again = [r for p in passes for r in p]
                call(pack("B", 13))
                send(b"\0")
                assert child.wait(timeout=10) == 0
            now = {f.relative_to(world).as_posix(): f.read_bytes() for f in world.rglob("*") if f.is_file()}
            print(f"read back no_save={no_save}: per pass={[len(p) for p in passes]} "
                  f"same_ids={len(ids & {r[-1] for r in again})} same_records={len(set(records) & set(again))} "
                  f"files_unchanged={now == files}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game_root", type=pathlib.Path)
    parser.add_argument("--cell-x", type=int, default=32)
    parser.add_argument("--cell-y", type=int, default=45)
    parser.add_argument("--javac", default="javac")
    args = parser.parse_args()
    probe(args.game_root.resolve(), args.cell_x, args.cell_y, args.javac)
