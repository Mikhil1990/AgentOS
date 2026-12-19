#!/bin/bash
D=/home/mikhil-shetty/Desktop/Files/AgentOS/training/model-search-2026-12-19/scripts
G=$HOME/models/inkling-2-mini/Inkling-2-Mini-UD-Q4_K_M.gguf
$D/subset.sh inkling-default $G
$D/subset.sh inkling-effort-none $G --chat-template-kwargs '{"reasoning_effort":"none"}'
$D/subset.sh inkling-effort-low $G --chat-template-kwargs '{"reasoning_effort":"low"}'
