// A Go program that writes its allocation profile for blamegraph.
//
//	go build -o app . && blamegraph gate --alloc-profile profile.pb.gz \
//	    --base "./app base" --head "./app head" --metrics cpu,alloc
//
// blamegraph sets BLAMEGRAPH_ALLOC_PROFILE to the file it will read after each run.
package main

import (
	"os"
	"runtime"
	"runtime/pprof"
)

var sink [][]byte

//go:noinline
func buildIndex(n int) {
	for i := 0; i < n; i++ {
		sink = append(sink, make([]byte, 64))
	}
}

func main() {
	// Record every allocation, not a sample; must be set before the allocations happen.
	runtime.MemProfileRate = 1
	head := len(os.Args) > 1 && os.Args[1] == "head"
	if head {
		buildIndex(30000)
	} else {
		buildIndex(10000)
	}
	path := os.Getenv("BLAMEGRAPH_ALLOC_PROFILE")
	if path == "" {
		return
	}
	f, err := os.Create(path)
	if err != nil {
		panic(err)
	}
	defer f.Close()
	runtime.GC() // profiles are published at the end of a GC cycle
	if err := pprof.Lookup("allocs").WriteTo(f, 0); err != nil {
		panic(err)
	}
}
