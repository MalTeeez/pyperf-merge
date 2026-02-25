## Overview

This program correlates python function callstacks from a perf report & a pyspy raw record file (with nothing ignored) to annotate the perf report with line-numbers.
It is a generally wonky implmentation, but seems to work for rough hotspots.

For info on usage, see an example at https://github.com/MalTeeez/python-perfanno-example in `tools/perf.sh`

P.S.: I know that this thing itself is kinda slow (kekw something for performance). That is basically only due to the giant pyspy files that have to be parsed. Can be improved, but could probably be parralelized easier.


## py-spy modifications

```
diff --git a/src/native_stack_trace.rs b/src/native_stack_trace.rs
index 15942ad..2edc544 100644
--- a/src/native_stack_trace.rs
+++ b/src/native_stack_trace.rs
@@ -90,6 +90,10 @@ impl NativeStack {
                         }
                     }
                     MergeType::MergePythonFrame => {
+                        // Push the native EvalFrame itself as a native frame
+                        if let Some(native_frame) = self.translate_native_frame(frame) {
+                            merged.push(native_frame);
+                        }
                         // if we have a corresponding python frame for the evalframe
                         // merge it into the stack. (if we're out of bounds a later
                         // check will pick up - and report overall totals mismatch)
@@ -239,16 +243,16 @@ impl NativeStack {
                     Some("PyEval") => match tokens.next() {
                         Some("EvalFrameDefault") => MergeType::MergePythonFrame,
                         Some("EvalFrameEx") => MergeType::MergePythonFrame,
-                        _ => MergeType::Ignore,
+                        _ => MergeType::MergeNativeFrame,
                     },
                     Some(prefix) if WHITELISTED_PREFIXES.contains(prefix) => {
                         MergeType::MergeNativeFrame
                     }
-                    _ => MergeType::Ignore,
+                    _ => MergeType::MergeNativeFrame,
                 }
             } else {
                 // is this correct? if we don't have a function name and in python binary should ignore?
-                MergeType::Ignore
+                MergeType::MergeNativeFrame
             }
         } else {
             MergeType::MergeNativeFrame
```