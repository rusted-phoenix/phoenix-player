#
# To learn more about a Podspec see http://guides.cocoapods.org/syntax/podspec.html.
# Run `pod lib lint phoenix_bridge.podspec` to validate before publishing.
#
Pod::Spec.new do |s|
  s.name             = 'phoenix_bridge'
  s.version          = '0.0.1'
  s.summary          = 'A new Flutter FFI plugin project.'
  s.description      = <<-DESC
A new Flutter FFI plugin project.
                       DESC
  s.homepage         = 'http://example.com'
  s.license          = { :file => '../LICENSE' }
  s.author           = { 'Your Company' => 'email@example.com' }

  # This will ensure the source files in Classes/ are included in the native
  # builds of apps using this FFI plugin. Podspec does not support relative
  # paths, so Classes contains a forwarder C file that relatively imports
  # `../src/*` so that the C sources can be shared among all target platforms.
  s.source           = { :path => '.' }
  s.source_files = 'Classes/**/*'
  s.dependency 'Flutter'
  s.platform = :ios, '11.0'

  # Flutter.framework does not contain a i386 slice.
  s.pod_target_xcconfig = { 'DEFINES_MODULE' => 'YES', 'EXCLUDED_ARCHS[sdk=iphonesimulator*]' => 'i386' }
  s.swift_version = '5.0'

  s.script_phase = {
    :name => 'Build Rust library',
    # First argument is relative path to the `rust` folder, second is name of rust library
    :script => 'sh "$PODS_TARGET_SRCROOT/../cargokit/build_pod.sh" ../../rust phoenix_bridge',
    :execution_position => :before_compile,
    :input_files => ['${BUILT_PRODUCTS_DIR}/cargokit_phony'],
    # Let XCode know that the static library referenced in -force_load below is
    # created by this build step.
    :output_files => ["${BUILT_PRODUCTS_DIR}/libphoenix_bridge.a"],
  }
  # Cast conversion: the in-app FFmpeg (tools/build-ffmpeg-ios.sh) goes into the Rust
  # library; the system frameworks and libraries it needs are listed in its link.txt.
  ffmpeg_link = File.join(File.dirname(File.realpath(__FILE__)), '..', '..', '..',
                          'third_party', 'ffmpeg', 'ios', 'aarch64-apple-ios', 'link.txt')
  # map + compact, not filter_map: macOS's own Ruby is 2.6, which lacks it.
  ffmpeg_system_libs = !File.exist?(ffmpeg_link) ? [] : File.readlines(ffmpeg_link).map(&:strip).map do |line|
    if line.start_with?('framework=')
      "-framework #{line.delete_prefix('framework=')}"
    elsif !line.empty? && !line.start_with?('static=', '#')
      "-l#{line.delete_prefix('dylib=')}"
    end
  end.compact
  s.pod_target_xcconfig = {
    'DEFINES_MODULE' => 'YES',
    # Flutter.framework does not contain a i386 slice.
    'EXCLUDED_ARCHS[sdk=iphonesimulator*]' => 'i386',
    'OTHER_LDFLAGS' => (['-force_load ${BUILT_PRODUCTS_DIR}/libphoenix_bridge.a'] + ffmpeg_system_libs).join(' '),
  }
end