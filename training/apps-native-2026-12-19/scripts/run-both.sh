#!/bin/bash
# Native run (D54) of the 60 v2 app cases: Granite (baseline settings) then Inkling (reasoning effort none).
D=/home/mikhil-shetty/Desktop/Files/AgentOS/training/apps-native-2026-12-19/scripts
$D/native.sh granite $HOME/models/granite-4.0-h-tiny-Q8_0.gguf
$D/native.sh inkling-none $HOME/models/inkling-2-mini/Inkling-2-Mini-UD-Q4_K_M.gguf --chat-template-kwargs '{"reasoning_effort":"none"}'
