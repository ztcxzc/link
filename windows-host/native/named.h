// SPDX-FileCopyrightText: 2027 ztcxzc
// SPDX-License-Identifier: GPL-3.0-only

// Shared by gaming_shim.cpp and lab_shim.cpp.
#pragma once

#define NOMINMAX
#include <windows.h>
#include <d3d11.h>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <string>

#include "components/Component.h"
#include "core/Context.h"
#include "core/Factory.h"
#include "core/PropertyStorageEx.h"

std::wstring lr_widen(const std::string& s);
std::string lr_text(const amf::AMFVariantStruct& v);
amf::AMFFactory* lr_factory(uint64_t* version);
