# What compiler/ uses and Water 0.6.0 does not have yet, in the words of 0.6.0. For `sed -E -f`, also
# that of macOS, which does not know `\b`.
# `Duration`, and `ns` behind a number
s/(: |-> )Duration([^A-Za-z0-9_]|$)/\1Int\2/g
s/([0-9])\.ns([^A-Za-z0-9_]|$)/\1\2/g
