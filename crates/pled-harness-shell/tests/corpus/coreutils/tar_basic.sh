# Report 5.5: tar -cf and -tf.
mkdir d; echo x > d/a; echo y > d/b
tar -cf t.tar d
tar -tf t.tar | sort
mkdir out; tar -xf t.tar -C out; cat out/d/a
