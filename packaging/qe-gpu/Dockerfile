# Quantum ESPRESSO with all of its programs on an NVIDIA GPU, for gamma's DFT studies.
#
# NVIDIA's NGC image (nvcr.io/hpc/quantum_espresso) ships pw.x and cp.x only;
# gamma's studies also run ph.x, dos.x, bands.x, projwfc.x and epsilon.x.
#
#   docker build -t gamma-qe-gpu --build-arg CUDA_CC=120 .
#
# CUDA_CC is the GPUs' compute capability without the dot: 80 (A100), 90 (H100),
# 100 (B200), 120 (RTX PRO 6000 Blackwell, RTX 50 series), 121 (GB10); several
# go comma-separated ("90,120").
# The image's CUDA version needs a driver at least as new; pick NVHPC and CUDA to match.
ARG NVHPC=26.9
ARG CUDA=13.3

FROM nvcr.io/nvidia/nvhpc:${NVHPC}-devel-cuda${CUDA}-ubuntu24.04 AS build
ARG QE=7.6
ARG CUDA_CC=120
ARG JOBS=32
RUN apt-get update \
 && apt-get install -y --no-install-recommends git cmake make pkg-config libfftw3-dev ca-certificates \
 && rm -rf /var/lib/apt/lists/*
RUN git clone --depth 1 -b qe-${QE} https://gitlab.com/QEF/q-e.git /src
# Serial GPU build: one process per GPU, OpenMP on the host side; HDF5 off, so
# wavefunctions are QE's portable Fortran files.
RUN cmake -S /src -B /build -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_C_COMPILER=nvc -DCMAKE_Fortran_COMPILER=nvfortran -DBLA_VENDOR=NVHPC \
      -DQE_GPU="openacc;cuda" -DQE_GPU_ARCHS="$(echo sm_${CUDA_CC} | sed 's/,/;sm_/g')" \
      -DQE_ENABLE_MPI=OFF -DQE_ENABLE_OPENMP=ON -DCMAKE_INSTALL_PREFIX=/opt/qe \
 && cmake --build /build -j${JOBS} \
 && cmake --install /build

FROM nvcr.io/nvidia/nvhpc:${NVHPC}-runtime-cuda${CUDA}-ubuntu24.04
RUN apt-get update \
 && apt-get install -y --no-install-recommends libfftw3-double3 \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /opt/qe /opt/qe
ENV PATH=/opt/qe/bin:$PATH OMP_NUM_THREADS=8
LABEL org.opencontainers.image.title="Quantum ESPRESSO (GPU) for gamma" \
      org.opencontainers.image.licenses="GPL-2.0-or-later"
