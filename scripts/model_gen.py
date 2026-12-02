#!/usr/bin/env python3

import os
from pathlib import Path
from jinja2 import Environment, FileSystemLoader
import xml.etree.ElementTree as ET

__DIR__ = Path(__file__).parent.resolve()
input_dir = f"{__DIR__}/input/"
output_dir = f"{__DIR__}/../src/models"
template_dir = f"{__DIR__}/templates/"

environment = Environment(loader=FileSystemLoader(template_dir))
model_tmpl = environment.get_template("model.txt")
mod_tmpl = environment.get_template("mod.txt")


def generate_from_xml(path: str) -> int:
    root = ET.parse(path).getroot()
    model = root.find("model")
    block = model.find("block")

    points = []
    for point in block.iterfind("point"):
        points.append({
            "id": point.attrib.get('id'),
            "type": transform_type(point),
            "type_upper": transform_type_upper(point),
            "offset": point.attrib.get('offset'),
            "length": get_length(point),
            "write_access": write_allowed(point),
            "value": transform_value(point),
        })

    model_id = model.attrib['id']
    model_len = model.attrib['len']
    content = model_tmpl.render(id=model_id, length=model_len, points=points)

    filename = f'model{model_id}.rs'
    with open(f'{output_dir}/{filename}', mode="w", encoding="utf-8") as results:
        results.write(content)
        return int(model_id)


def transform_type(point: ET.Element) -> str:
    type = point.attrib.get('type')
    match type:
        case "string": return "String"
        case "eui48": return "String"

        case "int16": return "i16"
        case "int32": return "i32"
        case "int64": return "i64"
        case "uint16": return "u16"
        case "uint32": return "u32"
        case "uint64": return "u64"
        case "float32": return "f32"

        case "ipaddr": return "u32"
        case "ipv6addr": return "u128"

        case "pad": return "u16"
        case "sunssf": return "i16"

        case "enum16": return "u16"
        case "enum32": return "u32"

        case "bitfield16": return "u16"
        case "bitfield32": return "u32"

        case "acc16": return "u16"
        case "acc32": return "u32"
        case "acc64": return "u64"

        case "count": return "u16"

        case _:
            print(f'No matching transformer for type: {type}')
            return type

def transform_type_upper(point: ET.Element) -> str:
    type = point.attrib.get('type')
    match type:
        case "string": return "String"
        case "eui48": return "String"

        case "int16": return "I16"
        case "int32": return "I32"
        case "int64": return "I64"
        case "uint16": return "U16"
        case "uint32": return "U32"
        case "uint64": return "U64"
        case "float32": return "F32"

        case "ipaddr": return "U32"
        case "ipv6addr": return "U128"

        case "pad": return "U16"
        case "sunssf": return "I16"

        case "enum16": return "U16"
        case "enum32": return "U32"

        case "bitfield16": return "U16"
        case "bitfield32": return "U32"

        case "acc16": return "U16"
        case "acc32": return "U32"
        case "acc64": return "U64"

        case "count": return "U16"

        case _:
            print(f'No matching transformer for type: {type}')
            return type


def transform_value(point: ET.Element) -> str:
    value = point.attrib.get('type')
    match value:
        case "string": return "String::new()"
        case "eui48": return "String::new()"

        case "int16": return "-32768i16"
        case "int32": return "-2147483648i32"
        case "int64": return "-9223372036854775808i64"
        case "uint16": return "0xFFFF"
        case "uint32": return "0xFFFFFFFF"
        case "uint64": return "0xFFFFFFFFFFFFFFFF"
        case "float32": return "f32::NAN"

        case "ipaddr": return "0"
        case "ipv6addr": return "0"

        case "pad": return "0x8000"
        case "sunssf": return "-32768i16"

        case "enum16": return "0xFFFF"
        case "enum32": return "0xFFFFFFFF"

        case "bitfield16": return "0xFFFF"
        case "bitfield32": return "0xFFFFFFFF"

        case "acc16": return "0"
        case "acc32": return "0"
        case "acc64": return "0"

        case "count": return "0"

        case _:
            print(f'No matching transformer for type: {type}')
            return value

def get_length(point: ET.Element) -> int:
    len = point.attrib.get('len')

    if len is None:
        match point.attrib.get('type'):
            case "eui48": return 3
            case "int16": return 1
            case "int32": return 2
            case "int64": return 4
            case "uint16": return 1
            case "uint32": return 2
            case "uint64": return 4
            case "float32": return 2
            case "pad": return 1
            case "sunssf": return 1
            case "enum16": return 1
            case "enum32": return 2
            case "bitfield16": return 1
            case "bitfield32": return 2
            case "acc16": return 1
            case "acc32": return 2
            case "acc64": return 4
            case _: return 1

    return len


def write_allowed(point: ET.Element) -> str:
    if 'w' in (point.attrib.get('access') or 'r'):
        return 'true'
    return 'false'


model_ids = []
with os.scandir(input_dir) as input_dir:
    for entry in input_dir:
        if entry.name.endswith(".xml") and entry.is_file():
            model_id = generate_from_xml(entry.path)
            model_ids.append(model_id)

with open(f'{output_dir}/mod.rs', mode="w", encoding="utf-8") as results:
    model_ids.sort()
    content = mod_tmpl.render(models=model_ids)
    results.write(content)
