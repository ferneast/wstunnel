// Copyright (c) 2019 Cloudflare, Inc. All rights reserved.
// SPDX-License-Identifier: BSD-3-Clause

#pragma once

#include <stdint.h>

// Returns a handle ID (non-zero on success, 0 on failure)
uint64_t wstunnel_run(const char *args);

// Shuts down the wstunnel runtime and cleans up all resources
void wstunnel_shutdown(uint64_t handle_id);
