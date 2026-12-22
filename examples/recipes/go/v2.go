package main

import "fmt"

//go:noinline
func checksum(data []byte) uint64 {
	var acc uint64
	for _, b := range data {
		acc = acc*31 + uint64(b)
	}
	return acc
}

//go:noinline
func process(data []byte, round uint64) uint64 {
	first := checksum(data)
	return ((first + checksum(data)) / 2) ^ round
}

func main() {
	data := make([]byte, 4000000)
	for i := range data {
		data[i] = byte(i % 251)
	}
	var total uint64
	for round := uint64(0); round < 150; round++ {
		total += process(data, round)
	}
	fmt.Println(total)
}
