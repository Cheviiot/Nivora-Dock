"""Build a fresh MCSManager preset and a minimal AutoModpack bootstrap."""
import argparse
import hashlib
import json
import struct
import shutil
import subprocess
from pathlib import Path
from urllib.request import Request, urlopen
from zipfile import ZipFile, ZIP_DEFLATED

ROOT = Path(__file__).parent
VERSION = "21.1.268"
NAME = "Nivora Foundry"
MODS = json.loads((ROOT / "lock.json").read_text())
INSTALLER = dict(url=f"https://maven.neoforged.net/releases/net/neoforged/neoforge/{VERSION}/neoforge-{VERSION}-installer.jar",
                 sha256="6e9da1f350ab34b303ebdec2d446389bd176632d84b61f7ba52eb5a80086c8ff")
BP = "sophisticatedbackpacks"
ST = "sophisticatedstorage"
# Preserve custom serializers, component transfer, tag alternatives and item conditions.
CHANGES = {
    BP: {
        "backpack": ("SLS/SCS/LAL", dict(A="andesite_alloy")),
        "copper_backpack": (" C /CBC/ C ", dict(C="copper_sheet")),
        "iron_backpack_from_copper": (None, dict(I="iron_sheet")),
        "iron_backpack": ("CIC/IBI/CIC", dict(C="copper_sheet", I="iron_sheet")),
        "gold_backpack": ("LGL/GBG/LGL", dict(G="golden_sheet", L="brass_sheet")),
        "diamond_backpack": ("DPD/DBD/DPD", dict(P="precision_mechanism")),
        "upgrade_base": ("SIS/ALA/SIS", dict(A="andesite_alloy", I="iron_sheet")),
    },
    ST: {
        "upgrade_base": ("PIP/APA/PIP", dict(A="andesite_alloy", I="iron_sheet")),
        "controller": ("SCS/FBF/SCS", dict(F="andesite_funnel")),
        "storage_link": (None, dict(P="brass_sheet")),
    },
    "createaddition": {
        "mechanical_crafting/alternator": (None, dict(R="precision_mechanism")),
        "mechanical_crafting/electric_motor": (None, dict(R="precision_mechanism")),
    },
    "ae2": {
        "network/blocks/energy_energy_acceptor": (None, dict(c="createaddition:copper_spool")),
        "network/blocks/storage_drive": ("aba/cpc/aba", dict(p="precision_mechanism")),
        "network/blocks/controller": ("aba/bcb/apa", dict(p="precision_mechanism")),
    },
}

# Parent links arrange the mechanical spine with side branches in the advancements tab.
STEPS = [
    ("root", None, "create:cogwheel", "Медный тракт", "Начните с андезита и железных самородков. Рецепты открываются клавишей R в JEI."),
    ("alloy", "root", "create:andesite_alloy", "Первый сплав", "Соедините андезит с железными или цинковыми самородками на верстаке."),
    ("bag", "alloy", BP+":backpack", "Полевой комплект", "Укрепите дно рюкзака андезитовым сплавом."),
    ("copper", "bag", BP+":copper_backpack", "Медная оправа", "Положите четыре медных листа вокруг рюкзака крестом."),
    ("iron", "copper", BP+":iron_backpack", "Железные плечи", "Добавьте четыре железных листа. Можно сразу собрать оба слоя вокруг обычного рюкзака."),
    ("gold", "iron", BP+":gold_backpack", "Латунные пряжки", "Четыре золотых листа по сторонам, четыре латунных по углам."),
    ("diamond", "gold", BP+":diamond_backpack", "Дальний рейс", "Установите два точных механизма и шесть алмазов."),
    ("press", "alloy", "create:mechanical_press", "Прокатный цех", "Подведите вращение от водяного колеса к прессу. Под ним оставьте место для заготовок."),
    ("depot", "press", ST+":controller", "Сортировочная", "Подключите деревянное хранилище к двум андезитовым воронкам и компараторам."),
    ("link", "depot", ST+":storage_link", "Запасной терминал", "Соберите связующее звено из латунного листа, жемчуга, камня и повторителя."),
    ("brass", "press", "create:brass_ingot", "Жёлтый металл", "Смешайте медь и цинк в нагретом бассейне под механическим миксером."),
    ("precision", "brass", "create:precision_mechanism", "Часовая точность", "Пропустите золотой лист через пять циклов установки шестерён и самородка."),
    ("power", "precision", "createaddition:alternator", "Сила тока", "Поместите точный механизм в центр генератора. Подайте вращение на вал."),
    ("motor", "power", "createaddition:electric_motor", "Обратный ход", "Электродвигатель вернёт вращение на удалённый участок линии."),
    ("energy", "power", "ae2:energy_acceptor", "Смена частоты", "Установите медную катушку в приёмщик энергии и подключите питание."),
    ("drive", "energy", "ae2:drive", "Архив", "Соберите накопитель с точным механизмом между стеклянными кабелями. Вставьте ячейку."),
    ("network", "drive", "ae2:controller", "Диспетчерская", "Замените нижний центральный кристалл контроллера точным механизмом."),
]


def encode(obj):
    return json.dumps(obj, ensure_ascii=False, indent=2) + "\n"


def datapack(jars):
    yield "pack.mcmeta", encode(dict(pack=dict(pack_format=48, description="Nivora Foundry • Медный тракт")))
    for mod in MODS:
        ns = mod["file"].split("-")[0]
        if mod["name"] == "ae2":
            ns = "ae2"
        if ns not in CHANGES and ns != "createdieselgenerators":
            continue
        path = jars / mod["file"]
        if not path.exists():
            path.parent.mkdir(parents=True, exist_ok=True)
            request = Request(mod["url"], headers={"User-Agent": "Nivora-Dock/1.0 (github.com/Cheviiot/Nivora-Dock)"})
            with urlopen(request, timeout=120) as response:
                content = response.read()
            if hashlib.sha512(content).hexdigest() != mod["hashes"]["sha512"]:
                raise ValueError(path)
            path.write_bytes(content)
        if hashlib.sha512(path.read_bytes()).hexdigest() != mod["hashes"]["sha512"]:
            raise ValueError(path)
        with ZipFile(path) as jar:
            if ns == "createdieselgenerators":
                # The optional Struts item has a conditional recipe but unconditional loot.
                key = "data/createdieselgenerators/loot_table/blocks/andesite_girder_strut.json"
                loot = json.loads(jar.read(key))
                loot["neoforge:conditions"] = [dict(type="neoforge:mod_loaded", modid="struts")]
                yield key, encode(loot)
            for recipe, (pattern, changes) in CHANGES.get(ns, {}).items():
                key = f"data/{ns}/recipe/{recipe}.json"
                data = json.loads(jar.read(key))
                if pattern:
                    data["pattern"] = pattern.split("/")
                for letter, item in changes.items():
                    data["key"][letter] = dict(item=item if ":" in item else "create:"+item)
                used = set("".join(data["pattern"])) - {" "}
                data["key"] = {k: data["key"][k] for k in sorted(used)}
                yield key, encode(data)
    for name, parent, item, title, desc in STEPS:
        display = dict(icon=dict(id=item), title=title, description=desc,
                       frame="challenge" if name in ("network", "diamond") else "task",
                       show_toast=bool(parent), announce_to_chat=False)
        entry = dict(display=display, criteria=dict(start=dict(trigger="minecraft:tick")))
        if parent:
            entry["parent"] = "foundry:"+parent
            entry["criteria"] = dict(get=dict(trigger="minecraft:inventory_changed",
                                               conditions=dict(items=[dict(items=item)])))
        else:
            display["background"] = "minecraft:textures/gui/advancements/backgrounds/stone.png"
        yield f"data/foundry/advancement/{name}.json", encode(entry)


def server_list(host):
    # Uncompressed NBT compound containing one entry in the servers list.
    def string(value):
        raw = value.encode("ascii")
        return struct.pack(">H", len(raw)) + raw

    return (bytes([10, 0, 0, 9]) + string("servers") + struct.pack(">BI", 10, 1)
            + bytes([8]) + string("name") + string(NAME)
            + bytes([8]) + string("ip") + string(host) + bytes([0, 0]))


def bundle(server, cache, mods):
    # The build cache is separate from the live instance. Never package player data.
    cache.mkdir(parents=True, exist_ok=True)
    with ZipFile(server) as z:
        for name in ("eula.txt", "release.json", "start.cjs"):
            z.extract(name, cache)
    subprocess.run(["node", "start.cjs", "--prepare-only"], cwd=cache, check=True)
    target = server.with_name("Foundry-ready.zip")
    tmp = target.with_suffix(".part")
    shutil.copyfile(server, tmp)
    try:
        with ZipFile(tmp, "a") as z:
            for path in sorted((cache/"libraries").rglob("*")):
                if path.is_file():
                    z.write(path, path.relative_to(cache))
            for mod in mods:
                base = "automodpack/host-modpack/main/" if mod["side"] == "client" else ""
                name = base + "mods/" + mod["file"]
                z.write(cache/name, name)
            z.writestr(".installed-"+VERSION, "")
        tmp.replace(target)
    finally:
        tmp.unlink(missing_ok=True)


def build(jars, out, accepted, host, offline):
    mods = [m for m in MODS if offline or m["name"] != "simple-login"]
    out.mkdir(parents=True, exist_ok=True)
    auto = next(m for m in MODS if m["name"] == "automodpack")
    shared = ["/mods/"+m["file"] for m in MODS if m["side"] == "both" and m != auto]
    config = dict(DO_NOT_CHANGE_IT=2, modpackName=NAME, modpackHost=True,
                  generateModpackOnStart=True, syncedFiles=shared, allowEditsInFiles=[],
                  autoExcludeServerSideMods=False, autoExcludeUnnecessaryFiles=False,
                  requireAutoModpackOnClient=True, bindPort=-1, disableInternalTLS=False,
                  nagMessage="Для входа импортируйте Foundry-client.mrpack или установите NeoForge 21.1.268 и AutoModpack 4.0.7.",
                  nagClickableMessage="Открыть AutoModpack",
                  validateSecrets=True, selfUpdater=False)
    with ZipFile(out/"Foundry-server.zip", "w", ZIP_DEFLATED) as z:
        for file in ("start.cjs", "server-icon.png"):
            z.write(ROOT/file, file)
        z.writestr("release.json", encode(dict(version=VERSION, installer=INSTALLER, mods=mods)))
        z.writestr("memory.txt", "-Xms1G\n-Xmx4G\n-XX:ActiveProcessorCount=4\n")
        z.writestr("eula.txt", "eula="+str(accepted).lower()+"\n")
        if offline:
            z.write(ROOT/"login.yml", "config/SimpleLogin/config.yml")
        secure = str(not offline).lower()
        z.writestr("server.properties", rf"""server-ip=
server-port=25565
online-mode={secure}
enforce-secure-profile={secure}
white-list={secure}
enforce-whitelist={secure}
enable-rcon=false
enable-query=false
max-players=8
view-distance=8
simulation-distance=5
motd=\u00a76\u00a7lNIVORA  \u00a7fFOUNDRY  \u00a78/  \u00a771.21.1\n\u00a73Create  \u00a78+  \u00a7bAE2  \u00a78+  \u00a76Sophisticated
""")
        z.writestr("automodpack/automodpack-server.json", encode(config))
        for name, content in datapack(jars):
            z.writestr("world/datapacks/foundry/"+name, content)
    if accepted:
        bundle(out/"Foundry-server.zip", jars.parent/("runtime-"+VERSION), mods)
    bootstrap = dict(path="mods/"+auto["file"], hashes=auto["hashes"], downloads=[auto["url"]],
                     fileSize=auto["size"], env=dict(client="required", server="unsupported"))
    index = dict(formatVersion=1, game="minecraft", versionId="1.0.0", name=NAME,
                 summary="Медный тракт • Create, AE2, Sophisticated", files=[bootstrap],
                 dependencies=dict(minecraft="1.21.1", neoforge=VERSION))
    with ZipFile(out/"Foundry-client.mrpack", "w", ZIP_DEFLATED) as z:
        if host:
            z.writestr("overrides/servers.dat", server_list(host))
        z.writestr("modrinth.index.json", encode(index))
        z.write(ROOT/"server-icon.png", "icon.png")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("jars", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--accept-eula", action="store_true", help="Only after accepting the Minecraft EULA")
    parser.add_argument("--host", help="Public DNS name in fresh player profiles")
    parser.add_argument("--offline", action="store_true", help="Open registration with SimpleLogin instead of Microsoft auth")
    args = parser.parse_args()
    build(args.jars, args.out, args.accept_eula, args.host, args.offline)
