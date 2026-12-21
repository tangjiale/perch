# 只在当前交互会话启用。记录 export 行，文件被原子替换后仅应用变化的字面值。
function _perch_env_sync {
  emulate -L zsh
  local -a _pe_stat match mbegin mend
  local MATCH MBEGIN MEND
  local -U _pe_keys
  local -A _pe_next
  local _pe_line _pe_name _pe_rhs _pe_path="$HOME/.zshrc"
  if [[ ! -e $_pe_path ]]; then
    _perch_env_inode=missing
    return 0
  fi
  [[ -f $_pe_path && -O $_pe_path && ! -L $_pe_path ]] || return 0
  zstat -A _pe_stat +inode -- "$_pe_path" || return 0
  [[ $_perch_env_inode != $_pe_stat[1] ]] || return 0
  while IFS= read -r _pe_line || [[ -n $_pe_line ]]; do
    [[ $_pe_line =~ '^[[:blank:]]*export[[:blank:]]+([a-zA-Z_][a-zA-Z_0-9]*)=(.*)$' ]] || continue
    _pe_next[$match[1]]=$match[2]
  done < "$_pe_path" || return 0
  if [[ -n $_perch_env_inode ]]; then
    _pe_keys=(${(k)_perch_env_lines} ${(k)_pe_next})
    for _pe_name in $_pe_keys; do
      [[ $_pe_name != _pe_* && $_pe_name != _perch_* ]] || continue
      [[ ${parameters[$_pe_name]-scalar} == scalar* && ${parameters[$_pe_name]} != *readonly* ]] || continue
      if (( ! ${+_pe_next[$_pe_name]} )); then
        unset -- "$_pe_name"
      elif (( ! ${+_perch_env_lines[$_pe_name]} )) || [[ $_pe_next[$_pe_name] != "$_perch_env_lines[$_pe_name]" ]]; then
        _pe_rhs=$_pe_next[$_pe_name]
        [[ $_pe_rhs =~ "^('([^']|'\\\\'')*')([[:blank:]]+(#.*)?)?$" ]] || continue
        typeset -gx -- "$_pe_name=${(Q)match[1]}"
      fi
    done
  fi
  _perch_env_lines=("${(@kv)_pe_next}")
  _perch_env_inode=$_pe_stat[1]
  return 0
}
typeset -gA _perch_env_lines
typeset -g _perch_env_inode=''
zmodload -F zsh/stat b:zstat && _perch_env_sync && autoload -Uz add-zsh-hook && add-zsh-hook preexec _perch_env_sync
