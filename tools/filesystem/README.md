# Filesystem tools

Implemented in Phase 1 in `dream-tools`: `fs_read`, `fs_write`,
`fs_list`, `fs_search`. All paths are confined to the workspace
root; every call passes the permission engine. Phase 2 adds
`fs_append`, `fs_move`, `fs_copy`, `fs_compare`, `fs_backup`,
`fs_zip_extract` (path-traversal safe), and `fs_delete` — which
checkpoints first and moves to trash, restorable with
`fs_restore`, never silent.
