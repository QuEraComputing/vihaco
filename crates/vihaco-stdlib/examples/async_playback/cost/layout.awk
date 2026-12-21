# SPDX-FileCopyrightText: 2026 The vihaco Authors
# SPDX-License-Identifier: MIT

# The issue future owns both the bound callable and the pinned invocation.
# Read their concrete sizes directly from its fields; anonymous closure names
# contain spans and change between the builder and handwritten builds.
/^print-type-size type:/ {
    issue = index($0, "type: `{async fn body of vihaco_stdlib::InstructionStream<") && index($0, "::step_async<")
    if (issue) issue_size = $(NF-4)
    if (index($0, "type: `{async fn body of backend::Backend::run_stream()}`")) stream = $(NF-4)
    if (index($0, "type: `vihaco_stdlib::FetchedInstruction<")) fetch = $(NF-4)
}
issue && /local `.pinned`:/ { invocation = $4 }
issue && /(upvar|local) `.run`:/ { callable = $4 }
END {
    if (!(fetch+0 && stream+0 && issue_size+0 && invocation+0 && callable+0)) exit 1
    print "fetch", fetch
    print "callable", callable
    print "invocation", invocation
    print "issue", issue_size
    print "stream", stream
}
